// Ported from larp-more-better v0.8.1, GPL-3.0-or-later
//! Controller haptics. Xbox trigger rumble starts at 60% unless already tuned in
//! controls.ini or with `LARP_IMPULSE_GAIN`. `LARP_TRIGGER_RUMBLE_GAIN` scales
//! the saved trigger strength at startup (0 = silent, 1 = unchanged).
//!
//! DualSense haptics (`LARP_DS_HAPTICS`, default on when a PlayStation
//! controller is detected; `0` disables): the PS5 build's haptic sounds,
//! played on the controller's actuators. Windows HID haptics output (GPL-3.0-or-later).
//!
//! Sounds meant for the pad's actuators carry effect route 7, which both
//! builds' mixers send to the `PadHaptics` mix group. A mix group is one of
//! the title's software submixes: per channel, a buffer of 256 floats each
//! mixer frame (pointers at group+0x670, channel count at group+0x7d0). The
//! PS5 build hands that stereo submix to its pad's haptics port; the Xbox
//! build makes the same group but gives it no output (no sends, nothing at
//! group+0x7b0), so it reaches no speaker.
//!
//! A hook in front of the mixer's per-group output step (`0x144e59960`, run
//! on the title's mixer thread once per frame for each live group) copies
//! that group's two channels into a ring; a thread of ours plays the ring on
//! channels 3 and 4 (the actuators) of the controller's 4-channel USB audio
//! endpoint, "Speakers (DualSense Wireless Controller)", through WASAPI in
//! shared mode. Channels 1 and 2 (the pad's speaker) stay silent. When the
//! group has nothing to play the title skips it, and the endpoint plays
//! silence.
//!
//! Gain: the title's audio settings give haptics +14 dB on PC with a PS5
//! controller (`Haptics_PC_With_PS5_Controller_Gain`, our case: Windows
//! audio to the controller) and +20 dB on the PS5 (`Haptics_PS5_Gain`); the
//! Xbox build applies neither. With the PS5 feel (`crate::feel`) the title
//! mixes at the PS5's gain and ours defaults to 0 dB; without it, +8 dB.
//! `LARP_HAPTICS_GAIN_DB` overrides it. `LARP_HAPTICS_LOG=1` logs the
//! group's state once and the levels and frame counts every few seconds.
//!
//! A DualSense plays its actuators and speaker only in haptics mode: while a
//! stream is open, its output reports leave the rumble-emulation bits clear
//! (`crate::playstation`) and the motors the title asks for play here as a
//! low hum. Over Bluetooth, which has no audio endpoint, the actuators get
//! 3 kHz samples in HID report 0x32. Both links are low-passed below the
//! pad's fold-back (`crate::band`) with the PS5 feel on.
//!
//! With the pad's speaker taking more than the radio, the voices of phone
//! calls play on it too: the line start marks a call's line, the voice slot it
//! takes is remembered, and the mixer reads that slot's route as the pad
//! speaker's (6).
//!
//! `dualsense-ps5.dll` in a mods folder does all of this itself: with it,
//! nothing here is placed.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

/// The mixer's per-group output step (title offset) and its first 17 bytes
/// (`push rsi; push rdi; push rbx; sub rsp, 0xa0; mov rsi, [rcx+0x7b0]`, all
/// position independent).
const OUTPUT_STEP: usize = 0x4e5_9960;
const OUTPUT_PROLOGUE: [u8; 17] = [
    0x56, 0x57, 0x53, 0x48, 0x81, 0xec, 0xa0, 0x00, 0x00, 0x00, 0x48, 0x8b, 0xb1, 0xb0, 0x07, 0x00,
    0x00,
];
/// The mix group manager (a pointer, title offset) and the `PadHaptics`
/// group's index (u16, a field of the audio engine object at 0x14aa31d00).
const MANAGER: usize = 0xa92_4088;
const PAD_HAPTICS_ID: usize = 0xaa3_6944;
/// In the manager: group count (u32) and the groups (pointer).
const GROUP_COUNT: usize = 0x14;
const GROUPS: usize = 0x18;
const GROUP_SIZE: usize = 0x820;
/// In a group: channel buffer pointers, channel count, output object,
/// output (send) count.
const GROUP_BUFFERS: usize = 0x670;
const GROUP_CHANNELS: usize = 0x7d0;
const GROUP_OUTPUT: usize = 0x7b0;
const GROUP_SENDS: usize = 0x7cc;
const GROUP_CAPACITY: usize = 0x10;
const REGISTERED: usize = 0x1240;
const REGISTERED_COUNT: usize = 0x12d0;
const REGISTERED_MAX: i32 = ((REGISTERED_COUNT - REGISTERED) / 8) as i32;

const PAD_HAPTICS_TAIL: usize = 0x5cb_302b;
const PAD_HAPTICS_TAIL_BYTES: [u8; 5] = [0xe9, 0x70, 0x8a, 0xc4, 0xff];
const REGISTER_GROUP: usize = 0x58f_baa0;
const REGISTER_GROUP_PROLOGUE: [u8; 7] = [0x48, 0x63, 0x81, 0xd0, 0x12, 0x00, 0x00];
const CREATE_GROUP: usize = 0x180_e380;
const CREATE_GROUP_PROLOGUE: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38,
];
const ROUTE_TABLE: usize = 0x674_f470;
const ROUTE_FIRST: usize = 2;
const ROUTE_SPEAKER: usize = 6;
const ROUTE_HAPTICS: usize = 7;
const ROUTE_NONE_TARGET: usize = 0x4de_7317;
const ROUTE_HAPTICS_TARGET: usize = 0x4de_7344;
const ROUTE_REWRITE: usize = 0x4de_69cf;
const ROUTE_REWRITE_BYTES: [u8; 10] = [0xbf, 0x02, 0x00, 0x00, 0x00, 0xe9, 0xdf, 0xfd, 0xff, 0xff];
const ROUTE_REWRITE_NEXT: usize = 0x4de_67b8;
const ROUTE6_BRANCH: usize = 0x4de_6bc0;
const ROUTE6_BRANCH_BYTES: [u8; 6] = [0x0f, 0x84, 0xf6, 0x03, 0x00, 0x00];
const ROUTE6_CASE: usize = 0x4de_6fbc;
const SEND: usize = 0x4de_7800;
const SEND_PROLOGUE: [u8; 9] = [0x48, 0x83, 0xec, 0x48, 0x83, 0xf9, 0xff, 0x74, 0x43];
const NO_GROUP: u32 = u32::MAX;
const PAD_CHANNELS: u32 = 2;

const RADIO_GROUP_STORE: usize = 0xb9_a3bd;
const RADIO_GROUP_STORE_BYTES: [u8; 9] = [0x66, 0x41, 0x89, 0x84, 0x24, 0x82, 0x03, 0x00, 0x00];
const RADIO_GROUP_STORE_NEXT: usize = RADIO_GROUP_STORE + RADIO_GROUP_STORE_BYTES.len();
const RADIO_ROUTE_STORE: [u8; 9] = [0x41, 0xc6, 0x84, 0x24, 0x94, 0x03, 0x00, 0x00, 0x06];
/// The radio's own way where nothing but the radio goes to the pad: a number the title gives no sound (its own end at 0x77, and it keeps 7 bits of
/// it), so that the phone and the menus, which are 6 too, stay on the main output.
const RADIO_ALONE: u8 = 0x7e;
/// `cmp ebp, 6; je ROUTE6_CASE`: which way a sound goes, [`ROUTE6_BRANCH`] with the comparison before it.
const ROUTE_CHOICE: usize = 0x4de_6bbd;
const ROUTE_CHOICE_BYTES: [u8; 9] = [0x83, 0xfd, 0x06, 0x0f, 0x84, 0xf6, 0x03, 0x00, 0x00];
const ROUTE_CHOICE_NEXT: usize = ROUTE_CHOICE + ROUTE_CHOICE_BYTES.len();
/// `cmp byte ptr [rbp + 0x8fe], 6`: the pad's sounds get no echo of the place. What it says is read two instructions later.
const DRY_ROUTE: usize = 0x148_1833;
const DRY_ROUTE_BYTES: [u8; 7] = [0x80, 0xbd, 0xfe, 0x08, 0x00, 0x00, 0x06];
const RADIO_UPDATE: usize = 0xb9_9f80;
const RADIO_UPDATE_PROLOGUE: [u8; 19] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0x08,
    0x04, 0x00, 0x00,
];
const RADIO_SOUND_B: usize = 0x18;
const SOUND_OF_HANDLE: usize = 0x4da_31b0;
const SOUND_OF_HANDLE_PROLOGUE: [u8; 5] = [0x44, 0x0f, 0xb6, 0x41, 0x06];
const SOUND_STOP: usize = 0x95_19a0;
const SOUND_STOP_PROLOGUE: [u8; 6] = [0x41, 0x56, 0x56, 0x57, 0x55, 0x53];
const SOUND_STOP_HASH: u32 = 0x7585_d45d;
const RADIO_SEEN_MAX: usize = 64;

/// The title's speech line start, `(line, params) -> byte`, and its first 12
/// bytes (eight register pushes, position independent).
const LINE_PLAY: usize = 0x1aa_9bb0;
const LINE_PLAY_PROLOGUE: [u8; 12] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];
static LINE_PLAY_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// `params+0x60` of a phone call's line (ambient and world dialogue carry `0xffffffff`).
const PHONE_ROUTE_HASH: u32 = 0x0008_77b9;

/// `movsx edi, byte ptr [rsi+0x52e]`: where the mixer reads each voice's output route.
const ROUTE_READ: usize = 0x4de_6766;
const ROUTE_READ_BYTES: [u8; 7] = [0x0f, 0xbe, 0xbe, 0x2e, 0x05, 0x00, 0x00];
const ROUTE_READ_NEXT: usize = ROUTE_READ + ROUTE_READ_BYTES.len();

/// Pool of 8 `SpchDsp` submix groups (routes 107..=114), its acquire function
/// and the two calls to it.
const SPCHDSP_POOL: usize = 0xaa3_68e8;
const SPCHDSP_ACQUIRE: usize = 0x84_0aa0;
const SPCHDSP_CALL_A: usize = 0x195_b7dd;
const SPCHDSP_CALL_A_BYTES: [u8; 5] = [0xe8, 0xbe, 0x52, 0xee, 0xfe];
const SPCHDSP_CALL_B: usize = 0x2a9_c37e;
const SPCHDSP_CALL_B_BYTES: [u8; 5] = [0xe8, 0x1d, 0x47, 0xda, 0xfd];
static SPCHDSP_BASE: AtomicUsize = AtomicUsize::new(0);
type SpchDspAcquire = unsafe extern "system" fn(usize, u32, u32) -> usize;

/// The pool's slots that hold a phone call's voice, one bit each.
static PHONE_SLOTS: AtomicU8 = AtomicU8::new(0);
/// `PHONE_SLOTS` while they are to play on the pad speaker, else zero (zero unless `LARP_DS_PHONE_CALLS=1` and `speaker && !only_radio`); the mixer reads it.
static PHONE_ROUTING: AtomicU8 = AtomicU8::new(0);
static PHONE_ROUTE_ENABLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static IN_PHONE_LINE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Voices of phone calls leave the main output only where the player asks for it (`LARP_DS_PHONE_CALLS=1`),
/// and only with all of the controller's sounds on its speaker.
fn routes_phone_voices(asked: Option<&str>, speaker: bool, only_radio: bool) -> bool {
    parse_haptics_setting(asked) == HapticsSetting::ForceOn && speaker && !only_radio
}

/// Samples per channel in a mixer frame.
const FRAME: usize = 256;
/// The mixer's and the controller's rate.
const RATE: u32 = 48_000;
/// Ring capacity in stereo frames (~85 ms); older audio is dropped beyond it.
const RING: usize = 4096;
/// Most frames kept waiting for the player (~43 ms).
const BACKLOG: usize = 2048;
/// Default output gain (dB) without PS5 feel (`Haptics_PS5_Gain` not patched).
const DEFAULT_GAIN_DB: f32 = 8.0;
/// Default output gain (dB) when PS5 feel patches `Haptics_PS5_Gain` (+20 dB):
/// -6 dB brings the mix to +14 dB, matching the title's own `Haptics_PC_With_PS5_Controller_Gain`
/// so continuous vehicle engine haptics don't clip and buzz on PC / Bluetooth actuators.
const PS5_GAIN_DEFAULT_DB: f32 = -6.0;
/// Safe clamp range for `LARP_HAPTICS_GAIN_DB` (dB).
const GAIN_DB_RANGE: std::ops::RangeInclusive<f32> = -24.0..=24.0;

static IMAGE: AtomicUsize = AtomicUsize::new(0);
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
static PLAYER_STARTED: AtomicBool = AtomicBool::new(false);
static ACTIVE: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
static LOG: AtomicBool = AtomicBool::new(false);
static DESCRIBED: AtomicBool = AtomicBool::new(false);
/// Linear gain, as f32 bits.
static GAIN: AtomicU32 = AtomicU32::new(0);
static SPEAKER_GAIN: AtomicU32 = AtomicU32::new(0x3f80_0000);
static SPEAKER: AtomicBool = AtomicBool::new(false);
static BT_SPEAKER: AtomicBool = AtomicBool::new(true);
static PLAYING: AtomicBool = AtomicBool::new(false);
static BT_SPEAKER_LIVE: AtomicBool = AtomicBool::new(false);
/// The pad speaker's sounds go to a DualShock 4 ([`crate::ds4_audio`]).
static DS4_LIVE: AtomicBool = AtomicBool::new(false);
static PAD_GROUP: AtomicUsize = AtomicUsize::new(0);
static PAD_ROUTE: AtomicU32 = AtomicU32::new(NO_GROUP);
static PAD_MANAGER: AtomicUsize = AtomicUsize::new(0);
static PAD_DESCRIBED: AtomicBool = AtomicBool::new(false);
static ROUTED: AtomicU32 = AtomicU32::new(0);
static ROUTE_SLOT: AtomicUsize = AtomicUsize::new(0);
static RADIO: AtomicBool = AtomicBool::new(true);
/// Nothing but the police radio goes to the pad's speaker.
static ONLY_RADIO: AtomicBool = AtomicBool::new(false);
static RADIO_SLOT: AtomicUsize = AtomicUsize::new(0);
static RADIO_GEN: AtomicU32 = AtomicU32::new(0);
static RADIO_WAS_ON: AtomicBool = AtomicBool::new(false);
static RADIO_SEEN: Mutex<Vec<(usize, u32)>> = Mutex::new(Vec::new());
static RADIO_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static RADIO_BASE: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HapticsSetting {
    Off,
    Auto,
    ForceOn,
}

fn parse_haptics_setting(raw: Option<&str>) -> HapticsSetting {
    let Some(val) = raw.map(str::trim) else {
        return HapticsSetting::Auto;
    };
    if val.is_empty() {
        return HapticsSetting::Auto;
    }
    if val == "0"
        || val.eq_ignore_ascii_case("off")
        || val.eq_ignore_ascii_case("false")
        || val.eq_ignore_ascii_case("no")
    {
        return HapticsSetting::Off;
    }
    if val == "1"
        || val.eq_ignore_ascii_case("on")
        || val.eq_ignore_ascii_case("true")
        || val.eq_ignore_ascii_case("yes")
    {
        return HapticsSetting::ForceOn;
    }
    HapticsSetting::Auto
}

/// Stereo frames from the mixer to the player.
struct Ring {
    data: Box<[[f32; 2]]>,
    start: usize,
    len: usize,
    /// For the log: mixer frames seen, frames dropped, peak before gain.
    frames: u64,
    dropped: u64,
    peak: f32,
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Self {
            data: vec![[0.0; 2]; capacity].into_boxed_slice(),
            start: 0,
            len: 0,
            frames: 0,
            dropped: 0,
            peak: 0.0,
        }
    }

    fn push(&mut self, left: &[f32], right: &[f32]) {
        let cap = self.data.len();
        for (&l, &r) in left.iter().zip(right) {
            if self.len == cap {
                self.start = (self.start + 1) % cap;
                self.len -= 1;
                self.dropped += 1;
            }
            self.data[(self.start + self.len) % cap] = [l, r];
            self.len += 1;
            self.peak = self.peak.max(l.abs()).max(r.abs());
        }
        self.frames += 1;
    }

    /// Takes up to `out.len()` frames; returns how many.
    fn pop_into(&mut self, out: &mut [[f32; 2]]) -> usize {
        let n = out.len().min(self.len);
        let cap = self.data.len();
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.data[(self.start + i) % cap];
        }
        self.start = (self.start + n) % cap;
        self.len -= n;
        n
    }

    /// Drops the oldest frames beyond `max`, so latency stays bounded when
    /// the mixer runs a little faster than the controller.
    fn trim(&mut self, max: usize) {
        if self.len > max {
            let extra = self.len - max;
            self.start = (self.start + extra) % self.data.len();
            self.len = max;
            self.dropped += extra as u64;
        }
    }

    fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
    }
}

static RING_STATE: Mutex<Option<Ring>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Ring>> {
    RING_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

static SPEAKER_RING: Mutex<Option<Ring>> = Mutex::new(None);

fn lock_speaker() -> std::sync::MutexGuard<'static, Option<Ring>> {
    SPEAKER_RING.lock().unwrap_or_else(|e| e.into_inner())
}

fn clear_rings() {
    if let Some(ring) = lock().as_mut() {
        ring.clear();
    }
    if let Some(ring) = lock_speaker().as_mut() {
        ring.clear();
    }
}

fn interleave(
    haptics: &[[f32; 2]],
    speaker: &[[f32; 2]],
    gain: f32,
    speaker_gain: f32,
    channels: usize,
    out: &mut [f32],
) {
    out.fill(0.0);
    if channels < 4 {
        return;
    }
    for (i, o) in out.chunks_exact_mut(channels).enumerate() {
        if let Some(frame) = speaker.get(i) {
            o[0] = (frame[0] * speaker_gain).clamp(-1.0, 1.0);
            o[1] = (frame[1] * speaker_gain).clamp(-1.0, 1.0);
        }
        if let Some(frame) = haptics.get(i) {
            o[2] = (frame[0] * gain).clamp(-1.0, 1.0);
            o[3] = (frame[1] * gain).clamp(-1.0, 1.0);
        }
    }
}

/// The linear gain for `db`, kept inside [`GAIN_DB_RANGE`].
fn linear_gain(db: f32) -> f32 {
    10f32.powf(db.clamp(*GAIN_DB_RANGE.start(), *GAIN_DB_RANGE.end()) / 20.0)
}

fn decibels_to_gain(raw: Option<&str>, default_db: f32) -> f32 {
    let db = raw
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|db| db.is_finite())
        .map(|db| db.clamp(*GAIN_DB_RANGE.start(), *GAIN_DB_RANGE.end()))
        .unwrap_or(default_db);
    10f32.powf(db / 20.0)
}

#[cfg(test)]
fn gain_from_text(raw: Option<&str>) -> f32 {
    decibels_to_gain(raw, DEFAULT_GAIN_DB)
}

fn speaker_gain_from_text(raw: Option<&str>) -> f32 {
    decibels_to_gain(raw, 0.0)
}

fn gain_from_env(ps5_gain: bool) -> f32 {
    decibels_to_gain(
        std::env::var("LARP_HAPTICS_GAIN_DB").ok().as_deref(),
        default_gain_db(ps5_gain),
    )
}

fn speaker_gain_from_env() -> f32 {
    speaker_gain_from_text(std::env::var("LARP_DS_SPEAKER_GAIN_DB").ok().as_deref())
}

/// How much louder the actuators are from now on than the game's own mix, in dB.
pub fn set_gain_db(db: f32) {
    if db.is_finite() {
        GAIN.store(linear_gain(db).to_bits(), Ordering::Relaxed);
    }
}

/// How much louder the controller's speaker is from now on than the game's own mix, in dB.
pub fn set_speaker_gain_db(db: f32) {
    if db.is_finite() {
        SPEAKER_GAIN.store(linear_gain(db).to_bits(), Ordering::Relaxed);
    }
}

/// Drops queued `PadHaptics` audio when the title's Vibration & Haptics Strength
/// slider is moved to 0 (#17).
pub(super) fn clear_pending() {
    if let Some(ring) = lock().as_mut() {
        ring.clear();
    }
}

/// The `PadHaptics` group, once the title has made it.
///
/// # Safety
/// The title's image is mapped at `base`.
unsafe fn pad_haptics_group(base: usize) -> Option<usize> {
    // SAFETY: globals of the mapped image; the manager and its groups are the
    // title's, alive while its mixer runs.
    unsafe {
        let manager = std::ptr::read_volatile((base + MANAGER) as *const usize);
        if manager == 0 {
            return None;
        }
        let id = std::ptr::read_volatile((base + PAD_HAPTICS_ID) as *const u16);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        (id != 0xffff && u32::from(id) < count && groups != 0)
            .then(|| groups + usize::from(id) * GROUP_SIZE)
    }
}

/// In front of the mixer's per-group output step.
unsafe extern "system" fn output_step(group: usize) -> usize {
    if ACTIVE.load(Ordering::Relaxed) {
        let base = IMAGE.load(Ordering::Relaxed);
        unsafe {
            if pad_haptics_group(base) == Some(group) {
                let feedback = crate::Feedback::current();
                if ENABLED.load(Ordering::Acquire) && feedback.enabled() && crate::frame::pads_focused() {
                    take(group, feedback);
                }
            } else if (SPEAKER.load(Ordering::Relaxed) || DS4_LIVE.load(Ordering::Relaxed))
                && group != 0
                && PAD_GROUP.load(Ordering::Acquire) == group
            {
                take_speaker(group);
            }
        }
    }
    let original = TRAMPOLINE.load(Ordering::Relaxed);
    // SAFETY: our trampoline executes the displaced prologue and jumps back.
    unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> usize>(original)(group) }
}

/// Copies the group's frame into the ring.
///
/// # Safety
/// `group` is the title's `PadHaptics` group, during its output step.
unsafe fn take(group: usize, feedback: crate::Feedback) {
    // SAFETY: fields of the title's group; its buffers hold FRAME floats each.
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        let buffers = (group + GROUP_BUFFERS) as *const *const f32;
        if LOG.load(Ordering::Relaxed) && !DESCRIBED.swap(true, Ordering::Relaxed) {
            tracing::info!(
                group = format_args!("{group:#x}"),
                channels,
                output = format_args!(
                    "{:#x}",
                    std::ptr::read_volatile((group + GROUP_OUTPUT) as *const usize)
                ),
                sends = std::ptr::read_volatile((group + GROUP_SENDS) as *const u32),
                "haptics: first PadHaptics frame"
            );
        }
        if channels == 0 {
            return;
        }
        let left = *buffers;
        let right = if channels >= 2 { *buffers.add(1) } else { left };
        if left.is_null() || right.is_null() {
            return;
        }
        let left = std::slice::from_raw_parts(left, FRAME);
        let right = std::slice::from_raw_parts(right, FRAME);
        let mut guard = lock();
        if feedback.allows()
            && let Some(ring) = guard.as_mut()
        {
            ring.push(left, right);
        }
    }
}

unsafe fn take_speaker(group: usize) {
    unsafe {
        if LOG.load(Ordering::Relaxed) && !PAD_DESCRIBED.swap(true, Ordering::Relaxed) {
            tracing::info!(
                group = format_args!("{group:#x}"),
                channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32),
                "haptics: first Pad (speaker) frame"
            );
        }
        if let Some(ring) = lock_speaker().as_mut() {
            take_mono(group, ring);
        }
    }
}

unsafe fn take_mono(group: usize, ring: &mut Ring) {
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32);
        if channels == 0 {
            return;
        }
        let first = std::ptr::read_volatile((group + GROUP_BUFFERS) as *const *const f32);
        if first.is_null() {
            return;
        }
        let mono = std::slice::from_raw_parts(first, FRAME);
        ring.push(mono, mono);
    }
}

type CreateGroup = unsafe extern "system" fn(usize, *const u8, u32, u8, u8, i32) -> usize;
type RegisterGroup = unsafe extern "system" fn(usize, usize) -> usize;

unsafe extern "system" fn after_pad_haptics(manager: usize, group: usize) -> usize {
    let base = IMAGE.load(Ordering::Relaxed);
    unsafe {
        let register = std::mem::transmute::<usize, RegisterGroup>(base + REGISTER_GROUP);
        let result = register(manager, group);
        make_pad_group(
            manager,
            std::mem::transmute::<usize, CreateGroup>(base + CREATE_GROUP),
            register,
        );
        result
    }
}

unsafe fn make_pad_group(manager: usize, create: CreateGroup, register: RegisterGroup) {
    if manager == 0 || PAD_MANAGER.swap(manager, Ordering::AcqRel) == manager {
        return;
    }
    unsafe {
        let capacity = std::ptr::read_volatile((manager + GROUP_CAPACITY) as *const u32);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let registered = std::ptr::read_volatile((manager + REGISTERED_COUNT) as *const i32);
        if count >= capacity || !(0..REGISTERED_MAX).contains(&registered) {
            tracing::warn!(
                count,
                capacity,
                registered,
                "haptics: no room for the Pad group; the pad speaker's sounds stay on the TV"
            );
            return;
        }
        let group = create(manager, c"Pad".as_ptr().cast(), PAD_CHANNELS, 1, 0, -1);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        if group == 0
            || groups == 0
            || group < groups
            || !(group - groups).is_multiple_of(GROUP_SIZE)
        {
            tracing::warn!("haptics: the title did not make the Pad group");
            return;
        }
        register(manager, group);
        let Ok(id) = u32::try_from((group - groups) / GROUP_SIZE) else {
            return;
        };
        PAD_ROUTE.store(id, Ordering::Release);
        PAD_GROUP.store(group, Ordering::Release);
        refresh_route_six();
        tracing::info!(
            id,
            channels = PAD_CHANNELS,
            group = format_args!("{group:#x}"),
            "haptics: made the Pad group (route 6, the pad speaker's sounds)"
        );
    }
}

/// Only where the player asks for it: the phone and the menus are heard on the main output otherwise.
fn speaker_enabled(text: Option<&str>) -> bool {
    parse_haptics_setting(text) == HapticsSetting::ForceOn
}

/// `LARP_DS_SPEAKER=police`: the police radio plays on the pad, the phone and the menus on the main output.
fn only_police_radio(text: Option<&str>) -> bool {
    text.is_some_and(|text| text.trim().eq_ignore_ascii_case("police"))
}

fn should_hook_pad_speaker(speaker_enabled: bool, ds4_audio: bool) -> bool {
    speaker_enabled || ds4_audio
}

pub(super) fn speaker_live_for(bluetooth: bool) -> bool {
    let output_ready = if bluetooth {
        BT_SPEAKER_LIVE.load(Ordering::Acquire)
    } else {
        PLAYING.load(Ordering::Acquire)
    };
    ACTIVE.load(Ordering::Relaxed)
        && output_ready
        && SPEAKER.load(Ordering::Relaxed)
        && PAD_GROUP.load(Ordering::Acquire) != 0
        && PAD_ROUTE.load(Ordering::Acquire) != NO_GROUP
}

pub(super) fn speaker_live() -> bool {
    ACTIVE.load(Ordering::Relaxed)
        && ((PLAYING.load(Ordering::Relaxed) || BT_SPEAKER_LIVE.load(Ordering::Relaxed))
            && SPEAKER.load(Ordering::Relaxed)
            || DS4_LIVE.load(Ordering::Relaxed))
        && PAD_GROUP.load(Ordering::Acquire) != 0
        && PAD_ROUTE.load(Ordering::Acquire) != NO_GROUP
}

fn route_six() -> u32 {
    if speaker_live() && !ONLY_RADIO.load(Ordering::Relaxed) { 6 } else { 2 }
}

fn radio_on() -> bool {
    RADIO.load(Ordering::Relaxed) && speaker_live()
}

fn refresh_route_six() {
    let slot = ROUTE_SLOT.load(Ordering::Acquire);
    if slot != 0 {
        unsafe { (*(slot as *const AtomicU32)).store(route_six(), Ordering::Relaxed) };
    }
    let slot = RADIO_SLOT.load(Ordering::Acquire);
    if slot != 0 {
        unsafe { (*(slot as *const AtomicU32)).store(u32::from(radio_on()), Ordering::Relaxed) };
    }
    let on = radio_on();
    if RADIO_WAS_ON.swap(on, Ordering::Relaxed) != on {
        RADIO_GEN.fetch_add(1, Ordering::Relaxed);
    }
    sync_phone_routing();
}

fn set_playing(playing: bool) {
    PLAYING.store(playing, Ordering::Release);
    refresh_route_six();
}

fn set_bt_speaker_live(live: bool) {
    if BT_SPEAKER_LIVE.swap(live, Ordering::AcqRel) != live {
        refresh_route_six();
    }
}

fn set_ds4_live(live: bool) {
    if DS4_LIVE.swap(live, Ordering::AcqRel) != live {
        refresh_route_six();
    }
}

extern "system" fn speaker_route(_engine: usize, _route: u32, _flag: u32) -> i32 {
    if speaker_live() {
        ROUTED.fetch_add(1, Ordering::Relaxed);
        PAD_ROUTE.load(Ordering::Acquire) as i32
    } else {
        0
    }
}

fn radio_needs_restart(seen: &mut Vec<(usize, u32)>, emitter: usize, generation: u32) -> bool {
    if generation == 0 {
        return false;
    }
    if let Some(entry) = seen.iter_mut().find(|(e, _)| *e == emitter) {
        if entry.1 == generation {
            return false;
        }
        entry.1 = generation;
        return true;
    }
    if seen.len() >= RADIO_SEEN_MAX {
        seen.remove(0);
    }
    seen.push((emitter, generation));
    true
}

extern "system" fn radio_update(emitter: usize, a: usize, b: usize, c: usize) -> usize {
    let generation = RADIO_GEN.load(Ordering::Relaxed);
    let restart = emitter != 0
        && radio_needs_restart(
            &mut RADIO_SEEN.lock().unwrap_or_else(|e| e.into_inner()),
            emitter,
            generation,
        );
    let base = RADIO_BASE.load(Ordering::Acquire);
    if restart && base != 0 {
        unsafe {
            let sound_of: extern "system" fn(usize) -> usize =
                std::mem::transmute(base + SOUND_OF_HANDLE);
            let stop: extern "system" fn(usize, u8, u32) = std::mem::transmute(base + SOUND_STOP);
            let sound = sound_of(emitter + RADIO_SOUND_B);
            if sound != 0 {
                stop(sound, 1, SOUND_STOP_HASH);
                tracing::info!(
                    emitter = format_args!("{emitter:#x}"),
                    "haptics: police radio restarted on its new route"
                );
            }
        }
    }
    let original: extern "system" fn(usize, usize, usize, usize) -> usize =
        unsafe { std::mem::transmute(RADIO_ORIGINAL.load(Ordering::Acquire)) };
    original(emitter, a, b, c)
}

fn radio_stub(at: usize, flag: usize, back: usize, route: u8) -> Option<[u8; 44]> {
    let disp = i32::try_from(flag as i64 - (at + 19) as i64).ok()?;
    let mut c = [0u8; 44];
    c[0..9].copy_from_slice(&RADIO_GROUP_STORE_BYTES);
    c[9..11].copy_from_slice(&[0xf7, 0x05]);
    c[11..15].copy_from_slice(&disp.to_le_bytes());
    c[15..19].copy_from_slice(&1u32.to_le_bytes());
    c[19..21].copy_from_slice(&[0x74, 30 - 21]);
    c[21..30].copy_from_slice(&RADIO_ROUTE_STORE);
    c[29] = route;
    c[30..32].copy_from_slice(&[0xff, 0x25]);
    c[36..44].copy_from_slice(&(back as u64).to_le_bytes());
    Some(c)
}

const SELECTOR_SIX_LEN: usize = 94;

fn selector_six(route: usize, send: usize, case: usize) -> [u8; SELECTOR_SIX_LEN] {
    let mut c = [0u8; SELECTOR_SIX_LEN];
    c[0..7].copy_from_slice(&[0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51]);
    c[7..11].copy_from_slice(&[0x48, 0x83, 0xec, 0x48]);
    c[11..17].copy_from_slice(&[0xc5, 0xf8, 0x11, 0x44, 0x24, 0x20]);
    c[17..23].copy_from_slice(&[0xc5, 0xf8, 0x11, 0x4c, 0x24, 0x30]);
    c[23..25].copy_from_slice(&[0x48, 0xb8]);
    c[25..33].copy_from_slice(&(route as u64).to_le_bytes());
    c[33..35].copy_from_slice(&[0x8b, 0x08]);
    c[35..39].copy_from_slice(&[0xc5, 0xca, 0x58, 0xce]);
    c[39..42].copy_from_slice(&[0x49, 0x89, 0xf8]);
    c[42..45].copy_from_slice(&[0x45, 0x31, 0xc9]);
    c[45..47].copy_from_slice(&[0x48, 0xb8]);
    c[47..55].copy_from_slice(&(send as u64).to_le_bytes());
    c[55..57].copy_from_slice(&[0xff, 0xd0]);
    c[57..63].copy_from_slice(&[0xc5, 0xf8, 0x10, 0x44, 0x24, 0x20]);
    c[63..69].copy_from_slice(&[0xc5, 0xf8, 0x10, 0x4c, 0x24, 0x30]);
    c[69..73].copy_from_slice(&[0x48, 0x83, 0xc4, 0x48]);
    c[73..80].copy_from_slice(&[0x41, 0x59, 0x41, 0x58, 0x5a, 0x59, 0x58]);
    c[80..86].copy_from_slice(&[0xff, 0x25, 0x00, 0x00, 0x00, 0x00]);
    c[86..94].copy_from_slice(&(case as u64).to_le_bytes());
    c
}

const ROUTE_CHOOSER_LEN: usize = 55;

/// In the place of [`ROUTE_CHOICE`]: 6 goes where it went, [`RADIO_ALONE`] to `selector` while the pad plays (`flag`), and all else on.
fn route_chooser(at: usize, flag: usize, selector: usize, on: usize, case: usize) -> Option<[u8; ROUTE_CHOOSER_LEN]> {
    let near = |from: usize, to: usize| i32::try_from(to as i64 - from as i64).ok();
    let mut c = [0u8; ROUTE_CHOOSER_LEN];
    c[0..5].copy_from_slice(&[0x83, 0xfd, 0x06, 0x74, 41 - 5]);
    c[5..10].copy_from_slice(&[0x83, 0xfd, RADIO_ALONE, 0x75, 27 - 10]);
    c[10..12].copy_from_slice(&[0xf7, 0x05]);
    c[12..16].copy_from_slice(&near(at + 20, flag)?.to_le_bytes());
    c[16..20].copy_from_slice(&1u32.to_le_bytes());
    c[20..22].copy_from_slice(&[0x74, 27 - 22]);
    c[22] = 0xe9;
    c[23..27].copy_from_slice(&near(at + 27, selector)?.to_le_bytes());
    c[27..41].copy_from_slice(&absolute_jump(on));
    c[41..55].copy_from_slice(&absolute_jump(case));
    Some(c)
}

const DRY_CHOOSER_LEN: usize = 30;

/// In the place of [`DRY_ROUTE`]: the radio's own way counts as 6 there.
fn dry_chooser(back: usize) -> [u8; DRY_CHOOSER_LEN] {
    let mut c = [0u8; DRY_CHOOSER_LEN];
    c[0..7].copy_from_slice(&DRY_ROUTE_BYTES);
    c[7..9].copy_from_slice(&[0x74, 16 - 9]);
    c[9..16].copy_from_slice(&DRY_ROUTE_BYTES);
    c[15] = RADIO_ALONE;
    c[16..30].copy_from_slice(&absolute_jump(back));
    c
}

fn branch_to(at: usize, target: usize) -> Option<[u8; 6]> {
    let rel = i32::try_from(target as i64 - (at + ROUTE6_BRANCH_BYTES.len()) as i64).ok()?;
    let mut je = [0x0f, 0x84, 0, 0, 0, 0];
    je[2..].copy_from_slice(&rel.to_le_bytes());
    Some(je)
}

/// Starts the WASAPI player thread and enables ring capture once (at startup
/// when a PlayStation pad is present or `LARP_DS_HAPTICS=1`, or later when a
/// PlayStation pad connects after launch).
fn start_player() {
    if STOPPING.load(Ordering::Acquire) || PLAYER_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    *lock() = Some(Ring::new(RING));
    *lock_speaker() = Some(Ring::new(RING));
    ACTIVE.store(true, Ordering::Release);
    if let Err(e) = std::thread::Builder::new()
        .name("input: haptics".into())
        .spawn(player::run)
    {
        ACTIVE.store(false, Ordering::Release);
        PLAYER_STARTED.store(false, Ordering::Release);
        tracing::warn!(error = %e, "haptics: the player thread did not start");
        return;
    }
    tracing::info!(
        gain_db = format_args!(
            "{:.1}",
            20.0 * f32::from_bits(GAIN.load(Ordering::Relaxed)).log10()
        ),
        speaker = SPEAKER.load(Ordering::Relaxed),
        only_police_radio = ONLY_RADIO.load(Ordering::Relaxed),
        police_radio = RADIO.load(Ordering::Relaxed),
        log = LOG.load(Ordering::Relaxed),
        "haptics: PadHaptics goes to the DualSense's actuators, the Pad group (route 6) to its speaker (LARP_DS_HAPTICS, LARP_DS_SPEAKER, LARP_DS_POLICE_RADIO, LARP_HAPTICS_GAIN_DB, LARP_DS_SPEAKER_GAIN_DB, LARP_HAPTICS_LOG)"
    );
}

static WAKE_SEQ: Mutex<u64> = Mutex::new(0);
static WAKE: Condvar = Condvar::new();

fn wake_seq() -> u64 {
    *WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub(super) fn wake_player() {
    let mut seq = WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *seq = seq.wrapping_add(1);
    WAKE.notify_all();
}

fn wait_for_retry(since_seq: u64, timeout: std::time::Duration) {
    let guard = WAKE_SEQ
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let _ = WAKE.wait_timeout_while(guard, timeout, |seq| {
        *seq == since_seq && !STOPPING.load(Ordering::Acquire)
    });
}

static ENABLED: AtomicBool = AtomicBool::new(true);
static BLUETOOTH_STREAMING: AtomicBool = AtomicBool::new(false);
static MOTORS: AtomicU32 = AtomicU32::new(0);
static BAND: AtomicBool = AtomicBool::new(false);
static DEFERRED: AtomicBool = AtomicBool::new(false);

/// File names the standalone DualSense PS5 mod goes by in a mods folder; it
/// plays the haptics, the pad speaker and the PS5 feel itself.
pub const DUALSENSE_MOD: [&str; 2] = ["dualsense-ps5.dll", "dualsense_ps5.dll"];

/// Whether haptics stream to a DualSense now.
pub(super) fn streams() -> bool {
    streaming(false) || streaming(true)
}

/// Whether the DualSense's stream runs: for the haptics, and with the in-game strength at 0 (`feedback` off) still for its speaker.
fn runs(feedback: bool, speaker: bool) -> bool {
    feedback || speaker
}

/// Whether haptics stream to a DualSense on this link now: its output
/// reports must then leave the rumble-emulation bits clear.
pub(super) fn streaming(bluetooth: bool) -> bool {
    if bluetooth {
        BLUETOOTH_STREAMING.load(Ordering::Acquire)
    } else {
        PLAYING.load(Ordering::Acquire)
    }
}

/// The motor speeds (heavy, light) the title asks of a streaming DualSense,
/// played as a hum.
pub(super) fn set_motors((heavy, light): (u16, u16)) {
    MOTORS.store(u32::from(heavy >> 8) << 8 | u32::from(light >> 8), Ordering::Relaxed);
}

fn motors() -> (f32, f32) {
    let m = MOTORS.load(Ordering::Relaxed);
    (f32::from((m >> 8) as u8) / 255.0, f32::from(m as u8) / 255.0)
}

/// Leaves haptics, the pad speaker and the PS5 feel to [`DUALSENSE_MOD`].
pub fn defer_to_mod() {
    DEFERRED.store(true, Ordering::Release);
}

fn dualsense_mod_loaded() -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    DUALSENSE_MOD.iter().any(|name| {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        !unsafe { GetModuleHandleW(wide.as_ptr()) }.is_null()
    })
}

fn yields_to_mod() -> bool {
    DEFERRED.load(Ordering::Acquire) || dualsense_mod_loaded()
}

/// The game's haptic sounds at the vibration strength the player set in our menu. (The motors' levels have it in them already.)
fn at_strength(frames: &mut [[f32; 2]], scale: f32) {
    if scale != 1.0 {
        for sample in frames.as_flattened_mut() {
            *sample *= scale;
        }
    }
}

#[derive(Default)]
struct Hum {
    t: u32,
}

impl Hum {
    const HEAVY_HZ: f32 = 60.0;
    const LIGHT_HZ: f32 = 160.0;
    const LEVEL: f32 = 0.5;

    fn add(&mut self, frames: &mut [[f32; 2]], (heavy, light): (f32, f32), scale: f32) -> bool {
        if heavy == 0.0 && light == 0.0 {
            self.t = 0;
            return false;
        }
        let step = std::f32::consts::TAU / RATE as f32;
        for frame in frames {
            let t = self.t as f32 * step;
            frame[0] += heavy * Self::LEVEL * scale * (Self::HEAVY_HZ * t).sin();
            frame[1] += light * Self::LEVEL * scale * (Self::LIGHT_HZ * t).sin();
            self.t = (self.t + 1) % (RATE / 20);
        }
        true
    }
}

const BT_STEP: usize = 16;
const BT_BLOCK: usize = BT_STEP * crate::playstation::HAPTICS_SAMPLES / 2;
/// DualSense plays each 480-sample Opus frame over one `512 / 48_000 s` tick
/// (`10.6667 ms`, effectively 45 kHz), so resample `512 -> 480` (ratio 16:15).
const BT_SPEAKER_FRAMES: usize = 480;

/// How long the Bluetooth stream stays awake at the end of a wait and looks at the clock. A sleep of Windows' ends some hundredths of a millisecond late,
/// so a report still goes out in time after 0.3 ms. With feedback off nothing goes out, and it only sleeps. `LARP_DS_BT_WAIT_OPT=0`: 1 ms always, as before.
fn bluetooth_awake(feedback: bool, short: bool) -> std::time::Duration {
    std::time::Duration::from_micros(match (short, feedback) {
        (false, _) => 1000,
        (true, true) => 300,
        (true, false) => 0,
    })
}

/// Sleeps until `awake` before `next`, and looks at the clock for the rest. How long it did that.
fn rest_until(next: std::time::Instant, awake: std::time::Duration) -> std::time::Duration {
    let left = next.saturating_duration_since(std::time::Instant::now());
    if left > awake {
        std::thread::sleep(left - awake);
    }
    let began = std::time::Instant::now();
    if !awake.is_zero() {
        while std::time::Instant::now() < next {
            std::hint::spin_loop();
        }
    }
    began.elapsed()
}
const BT_SPEAKER_BITRATE: i32 = 160_000;
/// Number of silence frames (~213 ms) sent after speaker audio ends so the
/// controller's Opus decoder decays cleanly before dropping back to `0x32`.
const BT_SPEAKER_TAIL: u32 = 20;
/// The longest Opus frame that fits report `0x35` beside the haptics (a frame at
/// [`BT_SPEAKER_BITRATE`] is 200 bytes).
const BT_SPEAKER_FRAME_MAX: usize = 251;

fn catmull_rom(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    0.5 * ((2.0 * y1)
        + (-y0 + y2) * t
        + (2.0 * y0 - 5.0 * y1 + 4.0 * y2 - y3) * t * t
        + (-y0 + 3.0 * y1 - 3.0 * y2 + y3) * t * t * t)
}

#[derive(Default)]
struct SpeakerResampler {
    hist: [f32; 3],
}

impl SpeakerResampler {
    fn reset(&mut self) {
        self.hist = [0.0; 3];
    }

    fn process(&mut self, input: &[f32; BT_BLOCK], out: &mut [f32; BT_SPEAKER_FRAMES]) {
        let mut buf = [0.0f32; BT_BLOCK + 3];
        buf[..3].copy_from_slice(&self.hist);
        buf[3..].copy_from_slice(input);
        for (k, dst) in out.iter_mut().enumerate() {
            let num = k * 16;
            let idx = num / 15;
            let t = (num % 15) as f32 / 15.0;
            let base = 2 + idx;
            *dst = catmull_rom(buf[base - 1], buf[base], buf[base + 1], buf[base + 2], t)
                .clamp(-1.0, 1.0);
        }
        self.hist.copy_from_slice(&input[BT_BLOCK - 3..]);
    }
}

/// Soft-knee headroom limiter for DualSense Bluetooth 0x32 samples:
/// transparent below `KNEE` (0.75), smoothly curving toward +/-1.0 above it
/// so loud continuous driving haptics don't hard-clip into square-wave buzz.
fn soft_limit(x: f32) -> f32 {
    const KNEE: f32 = 0.75;
    if !x.is_finite() {
        return 0.0;
    }
    let abs = x.abs();
    if abs <= KNEE {
        return x;
    }
    let room = 1.0 - KNEE;
    x.signum() * (KNEE + room * ((abs - KNEE) / room).tanh())
}

fn bluetooth_samples(
    band: &mut crate::band::Band,
    frames: &[[f32; 2]; BT_BLOCK],
    gain: f32,
) -> [i8; crate::playstation::HAPTICS_SAMPLES] {
    let mut out = [0i8; crate::playstation::HAPTICS_SAMPLES];
    for (chunk, pair) in frames.chunks_exact(BT_STEP).zip(out.chunks_exact_mut(2)) {
        let mut last = [0.0; 2];
        for frame in chunk {
            last = band.push([soft_limit(frame[0] * gain), soft_limit(frame[1] * gain)]);
        }
        for (sample, value) in pair.iter_mut().zip(last) {
            *sample = (value.clamp(-1.0, 1.0) * 127.0).round() as i8;
        }
    }
    out
}

fn default_gain_db(ps5_gain: bool) -> f32 {
    if ps5_gain { PS5_GAIN_DEFAULT_DB } else { DEFAULT_GAIN_DB }
}

#[cfg(test)]
fn set_haptics(on: bool) {
    ENABLED.store(on, Ordering::Release);
    if on && HOOKED.load(Ordering::Acquire) && crate::playstation::present() {
        start_player();
    } else if !on {
        clear_pending();
    }
    wake_player();
}

/// Called by [`crate::playstation`] when a PlayStation pad connects after
/// launch so USB PadHaptics starts automatically even if the pad was asleep or
/// unplugged at startup, and wakes an already-running player thread immediately
/// on USB replug instead of waiting out the 3-second retry sleep.
pub(super) fn on_playstation_connected() {
    if ENABLED.load(Ordering::Acquire) && HOOKED.load(Ordering::Acquire) && !STOPPING.load(Ordering::Acquire) {
        start_player();
        wake_player();
    }
}

/// Stops ring capture and signals the WASAPI player thread to stop on exit.
/// Safe and idempotent when called repeatedly or when haptics was never started.
pub(super) fn stop() {
    STOPPING.store(true, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    BLUETOOTH_STREAMING.store(false, Ordering::Release);
    set_playing(false);
    set_bt_speaker_live(false);
    set_ds4_live(false);
    clear_rings();
    wake_player();
}

#[cfg(test)]
pub(super) fn player_started_for_test() -> bool {
    PLAYER_STARTED.load(Ordering::Acquire)
}

#[cfg(test)]
pub(super) fn reset_for_test() {
    STOPPING.store(false, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    BLUETOOTH_STREAMING.store(false, Ordering::Release);
    set_bt_speaker_live(false);
    set_ds4_live(false);
}

fn ps5_feel_enabled(
    mode: crate::playstation::Mode,
    setting: Option<&str>,
    sony_present: impl FnOnce() -> bool,
) -> bool {
    mode != crate::playstation::Mode::Off && crate::feel::wanted(setting, sony_present)
}

/// Scales after the impulse model's motor floor, by the same control as the F1
/// slider, which the player can still move live without compounding the gain.
/// Nothing is taken away unasked: together with everything else that softened
/// the triggers, a default of 0.6 left a quarter of what they had in 0.7.1.
fn trigger_gain(setting: Option<&str>) -> f32 {
    setting
        .and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|g| g.is_finite())
        .map_or(1.0, |g| g.clamp(0.0, 1.0))
}

fn start_trigger_rumble() {
    use crate::vibration::{TRIGGER_KEY, set_strength, trigger_strength};

    // Input installation has already loaded controls.ini.
    let gain = trigger_gain(std::env::var("LARP_TRIGGER_RUMBLE_GAIN").ok().as_deref());
    set_strength(TRIGGER_KEY, trigger_strength() * gain);
}

fn phone_voices_allowed() -> bool {
    PHONE_ROUTE_ENABLED.load(Ordering::Relaxed)
        && SPEAKER.load(Ordering::Relaxed)
        && !ONLY_RADIO.load(Ordering::Relaxed)
        && speaker_live()
}

fn sync_phone_routing() {
    let mask = if phone_voices_allowed() {
        PHONE_SLOTS.load(Ordering::Relaxed)
    } else {
        0
    };
    PHONE_ROUTING.store(mask, Ordering::Release);
}

fn set_phone_slot(route: i32, is_phone: bool) {
    if !(107..=114).contains(&route) {
        return;
    }
    let bit = 1u8 << (route - 107) as u32;
    if is_phone {
        PHONE_SLOTS.fetch_or(bit, Ordering::AcqRel);
    } else {
        PHONE_SLOTS.fetch_and(!bit, Ordering::AcqRel);
    }
    sync_phone_routing();
}

/// `N` bytes of our own process; none for an address that is not readable.
fn peek<const N: usize>(at: usize) -> Option<[u8; N]> {
    use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
    if at == 0 {
        return None;
    }
    let mut out = [0u8; N];
    let mut got = 0;
    // SAFETY: reads into `out`; a bad address only fails.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const _, out.as_mut_ptr().cast(), N, &mut got) };
    (ok != 0 && got == N).then_some(out)
}

fn peek_u32(base: usize, offset: usize) -> Option<u32> {
    (base != 0).then(|| peek(base.wrapping_add(offset)))?.map(u32::from_le_bytes)
}

/// Remembers whether the slot `item`, just taken from the pool, holds a phone call.
fn note_phone_slot(pool: usize, item: usize, is_phone: bool) {
    let base = SPCHDSP_BASE.load(Ordering::Relaxed);
    if base == 0 || pool != base.wrapping_add(SPCHDSP_POOL) || item == 0 {
        return;
    }
    if let Some(route) = peek_u32(item, 0x10) {
        set_phone_slot(route as i32, is_phone);
    }
}

/// # Safety
/// Called only in place of the title's own calls, with their arguments.
unsafe fn spchdsp_acquire(pool: usize, owner_key: u32, speaker_hash: u32, is_phone: bool) -> usize {
    let target = SPCHDSP_BASE.load(Ordering::Acquire).wrapping_add(SPCHDSP_ACQUIRE);
    // SAFETY: the function the replaced call went to.
    let item = unsafe { std::mem::transmute::<usize, SpchDspAcquire>(target)(pool, owner_key, speaker_hash) };
    note_phone_slot(pool, item, is_phone);
    item
}

/// The call outside a line's start: the slot it takes holds no phone call.
unsafe extern "system" fn spchdsp_acquire_a(pool: usize, owner_key: u32, speaker_hash: u32) -> usize {
    // SAFETY: as the title called it.
    unsafe { spchdsp_acquire(pool, owner_key, speaker_hash, false) }
}

/// The call inside a line's start.
unsafe extern "system" fn spchdsp_acquire_b(pool: usize, owner_key: u32, speaker_hash: u32) -> usize {
    let is_phone = IN_PHONE_LINE.with(std::cell::Cell::get);
    // SAFETY: as the title called it.
    unsafe { spchdsp_acquire(pool, owner_key, speaker_hash, is_phone) }
}

/// # Safety
/// As [`install`].
unsafe fn hook_phone_slots(base: usize, size: usize) {
    SPCHDSP_BASE.store(base, Ordering::Release);
    for (rva, bytes, ours) in [
        (SPCHDSP_CALL_A, &SPCHDSP_CALL_A_BYTES, spchdsp_acquire_a as SpchDspAcquire as usize),
        (SPCHDSP_CALL_B, &SPCHDSP_CALL_B_BYTES, spchdsp_acquire_b as SpchDspAcquire as usize),
    ] {
        if rva + bytes.len() > size {
            tracing::warn!("haptics: phone voices stay off the pad speaker, the title differs");
            continue;
        }
        // SAFETY: a call in mapped code, checked against its bytes; the hook has its signature.
        if let Err(error) = unsafe { larp_loader::call_site(base + rva, bytes, ours) } {
            tracing::warn!(%error, "haptics: phone voices stay off the pad speaker, the slot call differs");
        }
    }
}

type LinePlay = unsafe extern "system" fn(usize, usize) -> u8;

/// The title's line start: marks a phone call's line on this thread, for the
/// slot it takes inside (when `LARP_DS_PHONE_CALLS=1` and `dsSpeaker = "all"`).
unsafe extern "system" fn line_play(line: usize, params: usize) -> u8 {
    let is_phone = peek_u32(params, 0x60) == Some(PHONE_ROUTE_HASH);
    let prev = IN_PHONE_LINE.with(|flag| flag.replace(is_phone));
    let original = LINE_PLAY_ORIGINAL.load(Ordering::Acquire);
    // SAFETY: the trampoline, or the hook that was there before, with the same signature.
    let result = unsafe { std::mem::transmute::<usize, LinePlay>(original)(line, params) };
    IN_PHONE_LINE.with(|flag| flag.set(prev));
    result
}

/// # Safety
/// As [`install`].
unsafe fn hook_line_play(base: usize, size: usize) {
    let ours: LinePlay = line_play;
    if LINE_PLAY + LINE_PLAY_PROLOGUE.len() > size {
        tracing::warn!("haptics: phone voices stay off the pad speaker, the title differs");
        return;
    }
    let site = base + LINE_PLAY;
    // SAFETY: eight whole pushes of a function in mapped code; the hook has its signature.
    let res = unsafe {
        larp_loader::detour(site, &LINE_PLAY_PROLOGUE, &[], ours as usize, &LINE_PLAY_ORIGINAL)
    };
    let Err(error) = res else { return };
    // Another hook's jump may be there already: go in front of it.
    if let Some(existing) = peek::<12>(site)
        && existing[0] == 0xE9
        && existing[6..12] == LINE_PLAY_PROLOGUE[6..12]
    {
        let rel = i32::from_le_bytes([existing[1], existing[2], existing[3], existing[4]]);
        let target = (site + 5).wrapping_add(rel as isize as usize);
        LINE_PLAY_ORIGINAL.store(target, Ordering::Release);
        // SAFETY: a jump in mapped code, its target saved above.
        if let Err(error) = unsafe { larp_loader::callhook::redirect_jmp_chain(site, ours as usize) } {
            tracing::warn!(?error, "haptics: phone voices stay off the pad speaker, the line start could not be chained");
        }
        return;
    }
    tracing::warn!(?error, "haptics: phone voices stay off the pad speaker, the line start differs");
}

/// # Safety
/// As [`install`].
unsafe fn hook_phone_route(base: usize, size: usize) {
    if ROUTE_READ + ROUTE_READ_BYTES.len() > size {
        tracing::warn!("haptics: phone voices stay off the pad speaker, the title differs");
        return;
    }
    let site = base + ROUTE_READ;
    if peek::<7>(site) != Some(ROUTE_READ_BYTES) {
        tracing::warn!("haptics: phone voices stay off the pad speaker, the route read differs");
        return;
    }
    // SAFETY: `base` is the mapped title.
    let page = unsafe { alloc_near(base) };
    let rel = i32::try_from(page as i64 - (site + 5) as i64);
    let (false, Ok(rel)) = (page.is_null(), rel) else {
        tracing::warn!("haptics: phone voices stay off the pad speaker, no memory near the title");
        return;
    };
    let code = phone_route_stub(PHONE_ROUTING.as_ptr() as usize, base + ROUTE_READ_NEXT);
    // SAFETY: a fresh executable page.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len()) };
    let mut jump = [0xe9, 0, 0, 0, 0, 0x90, 0x90];
    jump[1..5].copy_from_slice(&rel.to_le_bytes());
    // SAFETY: the verified 7-byte instruction at `site`.
    if !unsafe { write_image(site, &jump) } {
        tracing::warn!("haptics: phone voices stay off the pad speaker, the route read could not be written");
    }
}

/// Runs `movsx edi, byte ptr [rsi+0x52e]`, sets `edi` to 6 when the route is in
/// `107..=114` and its bit is set in `*mask`, keeps `rax` and `rcx` and jumps to
/// `back`. The flags are overwritten by `test rdx, rdx` at [`ROUTE_READ_NEXT`].
fn phone_route_stub(mask: usize, back: usize) -> [u8; 64] {
    let mut c = [0u8; 64];
    let mut i = 0;
    let mut push = |bytes: &[u8]| {
        c[i..i + bytes.len()].copy_from_slice(bytes);
        i += bytes.len();
    };
    push(&ROUTE_READ_BYTES);
    push(&[0x50, 0x51]); // push rax; push rcx
    push(&[0x40, 0x0f, 0xb6, 0xcf]); // movzx ecx, dil
    push(&[0x83, 0xe9, 107]); // sub ecx, 107
    push(&[0x83, 0xf9, 7]); // cmp ecx, 7
    push(&[0x77, 0x17]); // ja +23 (to pop)
    push(&[0x48, 0xb8]); // mov rax, mask
    push(&(mask as u64).to_le_bytes());
    push(&[0x0f, 0xb6, 0x00]); // movzx eax, byte ptr [rax]
    push(&[0x0f, 0xa3, 0xc8]); // bt eax, ecx
    push(&[0x73, 0x05]); // jnc +5 (to pop)
    push(&[0xbf, 0x06, 0x00, 0x00, 0x00]); // mov edi, 6
    push(&[0x59, 0x58]); // pop rcx; pop rax
    push(&[0xff, 0x25, 0x00, 0x00, 0x00, 0x00]); // jmp [rip+0]
    push(&(back as u64).to_le_bytes());
    c
}

/// Puts the hook in front of the mixer's output step and starts the player
/// when enabled (on by default when a PlayStation controller is detected or
/// connects later; `LARP_DS_HAPTICS=0` disables it).
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and nothing of it runs yet.
pub(super) unsafe fn install(base: usize, size: usize) {
    // Independent of the DualSense hooks, including when a mod owns them.
    start_trigger_rumble();
    let setting = parse_haptics_setting(std::env::var("LARP_DS_HAPTICS").ok().as_deref());
    ENABLED.store(setting != HapticsSetting::Off, Ordering::Release);
    if yields_to_mod() {
        tracing::info!(
            "haptics: dualsense-ps5.dll is in the mods; its haptics, pad speaker and PS5 feel are used instead of ours"
        );
        return;
    }
    let mut dualsense_at_boot = None;
    let mut dualsense_present = || *dualsense_at_boot.get_or_insert_with(crate::playstation::dualsense_present);
    let pad_mode = crate::playstation::mode();
    let ps5_feel = ps5_feel_enabled(pad_mode, std::env::var("LARP_DS_PS5_FEEL").ok().as_deref(), &mut dualsense_present);
    let feel = if ps5_feel {
        // SAFETY: the title is mapped and has yet to start.
        unsafe { crate::feel::install(base, size) }
    } else {
        crate::feel::Placed::default()
    };
    tracing::info!(
        ps5_gain = feel.gain,
        engine_haptics = feel.engine,
        shake_levels = feel.shake,
        "haptics: DualSense PS5 feel"
    );
    if setting != HapticsSetting::ForceOn && pad_mode == crate::playstation::Mode::Off {
        return;
    }
    LOG.store(crate::playstation::env_flag("LARP_HAPTICS_LOG"), Ordering::Relaxed);
    BAND.store(ps5_feel, Ordering::Relaxed);
    GAIN.store(
        gain_from_env(feel.gain).to_bits(),
        Ordering::Relaxed,
    );
    let asked = std::env::var("LARP_DS_SPEAKER").ok();
    let only_radio = only_police_radio(asked.as_deref());
    let speaker = only_radio || speaker_enabled(asked.as_deref());
    SPEAKER.store(speaker, Ordering::Relaxed);
    ONLY_RADIO.store(only_radio, Ordering::Relaxed);
    let route_phone_voices = routes_phone_voices(std::env::var("LARP_DS_PHONE_CALLS").ok().as_deref(), speaker, only_radio);
    PHONE_ROUTE_ENABLED.store(route_phone_voices, Ordering::Relaxed);
    if route_phone_voices {
        // SAFETY: the caller's promise.
        unsafe {
            hook_line_play(base, size);
            hook_phone_route(base, size);
            hook_phone_slots(base, size);
        }
    }
    let bt_speaker = parse_haptics_setting(std::env::var("LARP_DS_BT_SPEAKER").ok().as_deref());
    BT_SPEAKER.store(bt_speaker != HapticsSetting::Off, Ordering::Relaxed);
    SPEAKER_GAIN.store(speaker_gain_from_env().to_bits(), Ordering::Relaxed);
    let radio = parse_haptics_setting(std::env::var("LARP_DS_POLICE_RADIO").ok().as_deref());
    RADIO.store(only_radio || radio != HapticsSetting::Off, Ordering::Relaxed);
    IMAGE.store(base, Ordering::Relaxed);
    let ours: unsafe extern "system" fn(usize) -> usize = output_step;
    // SAFETY: whole instructions of a function in mapped code, none relative; the hook has its signature.
    let placed = unsafe { larp_loader::detour(base + OUTPUT_STEP, &OUTPUT_PROLOGUE, &[], ours as usize, &TRAMPOLINE) };
    if let Err(error) = placed {
        tracing::warn!(%error, "haptics: none, the mixer's output step is not as expected");
        return;
    }
    if should_hook_pad_speaker(speaker, crate::ds4_audio::route().is_some()) {
        if !unsafe { hook_pad_speaker(base, size) } {
            tracing::warn!(
                "haptics: the pad speaker is not hooked (another build?); its sounds stay on the TV"
            );
        }
    } else {
        tracing::info!(
            "haptics: pad speaker off by default (LARP_DS_SPEAKER=1 enables, =police for the police radio alone); controller-speaker and police-radio audio stay on main output"
        );
    }
    HOOKED.store(true, Ordering::Release);
    if setting == HapticsSetting::ForceOn || (setting != HapticsSetting::Off && dualsense_present()) {
        start_player();
    } else {
        tracing::info!(
            "haptics: mixer hook ready in standby (will start automatically when a PlayStation pad connects; LARP_DS_HAPTICS=0 disables)"
        );
    }
}

/// A page of our own that every part of the program at `base` reaches with a jump of 32 bits: below it, else above it.
///
/// # Safety
/// `base` is where the program is mapped.
pub(super) unsafe fn alloc_near(base: usize) -> *mut u8 {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
    };
    const GRANULE: usize = 0x1_0000;
    const REACH: usize = 0x6000_0000;
    /// More than the program's length.
    const ABOVE: usize = 0x1000_0000;
    let at = base & !(GRANULE - 1);
    let below = (1..=REACH / GRANULE).map_while(|n| at.checked_sub(n * GRANULE)).take_while(|&at| at >= GRANULE);
    let above = (ABOVE / GRANULE..REACH / GRANULE).map(|n| at + n * GRANULE);
    for at in below.chain(above) {
        // SAFETY: a new page, or none.
        let page = unsafe { VirtualAlloc(at as *const _, 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) };
        if !page.is_null() {
            return page.cast();
        }
    }
    std::ptr::null_mut()
}

pub(super) unsafe fn write_image(at: usize, bytes: &[u8]) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    let mut old = 0;
    unsafe {
        if VirtualProtect(
            at as *const _,
            bytes.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as *const _, bytes.len(), old, &mut old);
    }
    true
}

pub(super) fn absolute_jump(to: usize) -> [u8; 14] {
    let mut j = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    j[6..].copy_from_slice(&(to as u64).to_le_bytes());
    j
}

unsafe fn hook_pad_speaker(base: usize, size: usize) -> bool {
    let entry = |route: usize| ROUTE_TABLE + (route - ROUTE_FIRST) * 4;
    let in_image = |at: usize, len: usize| at + len <= size;
    if !in_image(PAD_HAPTICS_TAIL, PAD_HAPTICS_TAIL_BYTES.len())
        || !in_image(ROUTE_REWRITE, ROUTE_REWRITE_BYTES.len())
        || !in_image(ROUTE6_BRANCH, ROUTE6_BRANCH_BYTES.len())
        || !in_image(SEND, SEND_PROLOGUE.len())
        || !in_image(RADIO_GROUP_STORE, RADIO_GROUP_STORE_BYTES.len())
        || !in_image(RADIO_UPDATE, RADIO_UPDATE_PROLOGUE.len())
        || !in_image(SOUND_OF_HANDLE, SOUND_OF_HANDLE_PROLOGUE.len())
        || !in_image(SOUND_STOP, SOUND_STOP_PROLOGUE.len())
        || !in_image(REGISTER_GROUP, REGISTER_GROUP_PROLOGUE.len())
        || !in_image(CREATE_GROUP, CREATE_GROUP_PROLOGUE.len())
        || !in_image(entry(ROUTE_HAPTICS), 4)
    {
        return false;
    }
    let bytes =
        |at: usize, len: usize| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) };
    let table =
        |route: usize| unsafe { std::ptr::read_unaligned((base + entry(route)) as *const i32) };
    let points_at = |route: usize, target: usize| {
        (ROUTE_TABLE as i64 + i64::from(table(route))) == target as i64
    };
    if bytes(PAD_HAPTICS_TAIL, PAD_HAPTICS_TAIL_BYTES.len()) != PAD_HAPTICS_TAIL_BYTES
        || bytes(ROUTE_REWRITE, ROUTE_REWRITE_BYTES.len()) != ROUTE_REWRITE_BYTES
        || bytes(ROUTE6_BRANCH, ROUTE6_BRANCH_BYTES.len()) != ROUTE6_BRANCH_BYTES
        || bytes(SEND, SEND_PROLOGUE.len()) != SEND_PROLOGUE
        || bytes(RADIO_GROUP_STORE, RADIO_GROUP_STORE_BYTES.len()) != RADIO_GROUP_STORE_BYTES
        || bytes(RADIO_UPDATE, RADIO_UPDATE_PROLOGUE.len()) != RADIO_UPDATE_PROLOGUE
        || bytes(SOUND_OF_HANDLE, SOUND_OF_HANDLE_PROLOGUE.len()) != SOUND_OF_HANDLE_PROLOGUE
        || bytes(SOUND_STOP, SOUND_STOP_PROLOGUE.len()) != SOUND_STOP_PROLOGUE
        || bytes(REGISTER_GROUP, REGISTER_GROUP_PROLOGUE.len()) != REGISTER_GROUP_PROLOGUE
        || bytes(CREATE_GROUP, CREATE_GROUP_PROLOGUE.len()) != CREATE_GROUP_PROLOGUE
        || !points_at(ROUTE_SPEAKER, ROUTE_NONE_TARGET)
        || !points_at(ROUTE_HAPTICS, ROUTE_HAPTICS_TARGET)
    {
        return false;
    }
    let only_radio = ONLY_RADIO.load(Ordering::Relaxed);
    if only_radio
        && (!in_image(ROUTE_CHOICE, ROUTE_CHOICE_BYTES.len())
            || !in_image(DRY_ROUTE, DRY_ROUTE_BYTES.len())
            || bytes(ROUTE_CHOICE, ROUTE_CHOICE_BYTES.len()) != ROUTE_CHOICE_BYTES
            || bytes(DRY_ROUTE, DRY_ROUTE_BYTES.len()) != DRY_ROUTE_BYTES)
    {
        return false;
    }
    let page = unsafe { alloc_near(base) };
    if page.is_null() {
        return false;
    }
    let page = page as usize;
    let tail_stub = page;
    let route_stub = page + 16;
    let rewrite_stub = page + 32;
    let slot = page + 64;
    let radio_flag = page + 72;
    let radio_at = page + 96;
    let update_trampoline = page + 160;
    let update_stub = page + 208;
    let selector_stub = page + 240;
    let chooser_stub = page + 352;
    let dry_stub = page + 416;
    let rel = |from: usize, to: usize| i32::try_from(to as i64 - from as i64).ok();
    let (Some(tail_rel), Some(route_rel), Some(rewrite_rel), Some(slot_rel)) = (
        rel(base + PAD_HAPTICS_TAIL + PAD_HAPTICS_TAIL_BYTES.len(), tail_stub),
        rel(base + ROUTE_TABLE, route_stub),
        rel(base + ROUTE_REWRITE + 5, rewrite_stub),
        rel(rewrite_stub + 6, slot),
    ) else {
        return false;
    };
    let Some(update_rel) = rel(base + RADIO_UPDATE + 5, update_stub) else {
        return false;
    };
    let (Some(radio), Some(radio_rel)) = (
        radio_stub(radio_at, radio_flag, base + RADIO_GROUP_STORE_NEXT, if only_radio { RADIO_ALONE } else { ROUTE_SPEAKER as u8 }),
        rel(base + RADIO_GROUP_STORE + 5, radio_at),
    ) else {
        return false;
    };
    let Some(selector_branch) = branch_to(base + ROUTE6_BRANCH, selector_stub) else {
        return false;
    };
    let (Some(chooser), Some(choice_rel), Some(dry_rel)) = (
        route_chooser(chooser_stub, radio_flag, selector_stub, base + ROUTE_CHOICE_NEXT, base + ROUTE6_CASE),
        rel(base + ROUTE_CHOICE + 5, chooser_stub),
        rel(base + DRY_ROUTE + 5, dry_stub),
    ) else {
        return false;
    };
    let dry = dry_chooser(base + DRY_ROUTE + DRY_ROUTE_BYTES.len());
    let selector = selector_six(
        std::ptr::from_ref(&PAD_ROUTE) as usize,
        base + SEND,
        base + ROUTE6_CASE,
    );
    unsafe {
        let after =
            absolute_jump(after_pad_haptics as unsafe extern "system" fn(usize, usize) -> usize as usize);
        std::ptr::copy_nonoverlapping(after.as_ptr(), tail_stub as *mut u8, after.len());
        let route =
            absolute_jump(speaker_route as extern "system" fn(usize, u32, u32) -> i32 as usize);
        std::ptr::copy_nonoverlapping(route.as_ptr(), route_stub as *mut u8, route.len());
        let mut load = [0x8b, 0x3d, 0, 0, 0, 0];
        load[2..].copy_from_slice(&slot_rel.to_le_bytes());
        std::ptr::copy_nonoverlapping(load.as_ptr(), rewrite_stub as *mut u8, load.len());
        let on = absolute_jump(base + ROUTE_REWRITE_NEXT);
        std::ptr::copy_nonoverlapping(on.as_ptr(), (rewrite_stub + 6) as *mut u8, on.len());
        (*(slot as *const AtomicU32)).store(2, Ordering::Relaxed);
        std::ptr::copy_nonoverlapping(radio.as_ptr(), radio_at as *mut u8, radio.len());
        (*(radio_flag as *const AtomicU32)).store(0, Ordering::Relaxed);
        let prologue = RADIO_UPDATE_PROLOGUE;
        std::ptr::copy_nonoverlapping(
            prologue.as_ptr(),
            update_trampoline as *mut u8,
            prologue.len(),
        );
        let back = absolute_jump(base + RADIO_UPDATE + prologue.len());
        std::ptr::copy_nonoverlapping(
            back.as_ptr(),
            (update_trampoline + prologue.len()) as *mut u8,
            back.len(),
        );
        let ours = absolute_jump(
            radio_update as extern "system" fn(usize, usize, usize, usize) -> usize as usize,
        );
        std::ptr::copy_nonoverlapping(ours.as_ptr(), update_stub as *mut u8, ours.len());
        std::ptr::copy_nonoverlapping(selector.as_ptr(), selector_stub as *mut u8, selector.len());
        std::ptr::copy_nonoverlapping(chooser.as_ptr(), chooser_stub as *mut u8, chooser.len());
        std::ptr::copy_nonoverlapping(dry.as_ptr(), dry_stub as *mut u8, dry.len());
    }
    ROUTE_SLOT.store(slot, Ordering::Release);
    RADIO_SLOT.store(radio_flag, Ordering::Release);
    RADIO_ORIGINAL.store(update_trampoline, Ordering::Release);
    RADIO_BASE.store(base, Ordering::Release);
    let mut update_jump = [0xe9, 0, 0, 0, 0];
    update_jump[1..].copy_from_slice(&update_rel.to_le_bytes());
    let mut radio_jump = [0xe9, 0, 0, 0, 0, 0x0f, 0x1f, 0x40, 0x00];
    radio_jump[1..5].copy_from_slice(&radio_rel.to_le_bytes());
    let mut tail = [0xe9, 0, 0, 0, 0];
    tail[1..].copy_from_slice(&tail_rel.to_le_bytes());
    let mut rewrite = [0xe9, 0, 0, 0, 0];
    rewrite[1..].copy_from_slice(&rewrite_rel.to_le_bytes());
    unsafe {
        write_image(base + PAD_HAPTICS_TAIL, &tail)
            && write_image(base + entry(ROUTE_SPEAKER), &route_rel.to_le_bytes())
            && if only_radio {
                let mut choice = [0xe9, 0, 0, 0, 0, 0x0f, 0x1f, 0x40, 0x00];
                choice[1..5].copy_from_slice(&choice_rel.to_le_bytes());
                let mut dry = [0xe9, 0, 0, 0, 0, 0x66, 0x90];
                dry[1..5].copy_from_slice(&dry_rel.to_le_bytes());
                write_image(base + ROUTE_CHOICE, &choice) && write_image(base + DRY_ROUTE, &dry)
            } else {
                write_image(base + ROUTE6_BRANCH, &selector_branch)
            }
            && write_image(base + ROUTE_REWRITE, &rewrite)
            && write_image(base + RADIO_GROUP_STORE, &radio_jump)
            && write_image(base + RADIO_UPDATE, &update_jump)
    }
}

/// Plays the ring on the controller's audio endpoint.
mod player {
    use super::{
        BACKLOG, BAND, BLUETOOTH_STREAMING, BT_BLOCK, BT_SPEAKER, BT_SPEAKER_BITRATE,
        BT_SPEAKER_FRAME_MAX, BT_SPEAKER_FRAMES, BT_SPEAKER_TAIL, BT_STEP, GAIN, Hum, LOG, RATE,
        ROUTED, SPEAKER, SPEAKER_GAIN, STOPPING, SpeakerResampler, at_strength, bluetooth_samples,
        clear_rings, interleave, lock, lock_speaker, motors, set_bt_speaker_live, set_ds4_live, set_playing,
        soft_limit,
    };
    use crate::band::Band;
    use crate::playstation::{BluetoothHaptics, Ds4Stream, bluetooth_audio_report, haptics_report};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioClient, IAudioRenderClient, IMMDevice,
        IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        STGM_READ,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::core::GUID;

    /// `PKEY_Device_FriendlyName`.
    const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };
    /// Buffer asked of WASAPI and how full we keep it (100 ns units / frames).
    const BUFFER_HNS: i64 = 400_000;
    const TARGET_FRAMES: u32 = RATE / 1000 * 25;
    /// `WAVE_FORMAT_IEEE_FLOAT` and `WAVE_FORMAT_EXTENSIBLE`.
    const FLOAT_TAG: u16 = 3;
    const EXTENSIBLE_TAG: u16 = 0xfffe;
    /// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
    const FLOAT_SUBTYPE: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) enum AudioTransport {
        None,
        Usb,
        Bluetooth,
    }

    pub(super) fn select_audio_transport(
        hid_bt: Option<bool>,
        usb_endpoint_found: bool,
        bt_available: bool,
    ) -> AudioTransport {
        match hid_bt {
            Some(true) if bt_available => AudioTransport::Bluetooth,
            Some(true) => AudioTransport::None,
            Some(false) if usb_endpoint_found => AudioTransport::Usb,
            Some(false) => AudioTransport::None,
            None if usb_endpoint_found => AudioTransport::Usb,
            None if bt_available => AudioTransport::Bluetooth,
            None => AudioTransport::None,
        }
    }

    pub fn run() {
        // SAFETY: COM on this thread of ours.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            tracing::warn!(error = %e, "haptics: no COM; not played");
            return;
        }
        let mut announced = false;
        let mut ds4 = Ds4Tries::default();
        while !STOPPING.load(Ordering::Acquire) {
            let before_probe = super::wake_seq();
            let hid_bt = crate::playstation::dualsense_transport();
            // SAFETY: COM calls with parameters built here (skipped while BT owns the pad).
            let usb = if hid_bt == Some(true) {
                Ok(None)
            } else {
                unsafe { find() }
            };
            match usb {
                Ok(Some((device, name))) => {
                    announced = false;
                    // SAFETY: as above.
                    let played = unsafe { play(&device, &name) };
                    set_playing(false);
                    if let Err(e) = played
                        && !STOPPING.load(Ordering::Acquire)
                    {
                        tracing::warn!(error = %e, "haptics: playback stopped; looking for the controller again");
                    }
                }
                Ok(None) => {
                    let bt_link = if hid_bt == Some(false) {
                        None
                    } else {
                        BluetoothHaptics::open()
                    };
                    match select_audio_transport(hid_bt, false, bt_link.is_some()) {
                        AudioTransport::Bluetooth => {
                            if let Some(link) = bt_link {
                                announced = false;
                                play_bluetooth(&link);
                            }
                        }
                        AudioTransport::None if hid_bt.is_none() && ds4.play() => announced = false,
                        AudioTransport::None if !announced => {
                            if hid_bt == Some(true) {
                                tracing::warn!(
                                    "haptics: Bluetooth DualSense open but could not open HID write handle; retrying"
                                );
                            } else if hid_bt == Some(false) {
                                tracing::warn!(
                                    "haptics: wired DualSense connected without a 4-channel USB audio endpoint yet; retrying"
                                );
                            } else {
                                tracing::warn!(
                                    "haptics: no 4-channel DualSense audio endpoint and no Bluetooth DualSense; looking again every few seconds"
                                );
                            }
                            announced = true;
                        }
                        _ => {}
                    }
                }
                Err(e) => tracing::warn!(error = %e, "haptics: could not list audio endpoints"),
            }
            clear_rings();
            if STOPPING.load(Ordering::Acquire) {
                break;
            }
            super::wait_for_retry(before_probe, Duration::from_secs(3));
        }
    }

    /// Whether an endpoint name is the controller's.
    pub(super) fn is_dualsense(name: &str) -> bool {
        name.contains("DualSense") || name.contains("Wireless Controller")
    }

    /// Picks the first matching DualSense candidate whose probed channel count
    /// is 4, skipping non-DualSense endpoints and any candidate whose probe
    /// fails (e.g. a stale or asleep Bluetooth "Wireless Controller" endpoint).
    pub(super) fn select_endpoint<D, E, I, F>(candidates: I, mut probe_channels: F) -> Option<(D, String)>
    where
        I: IntoIterator<Item = (D, String)>,
        F: FnMut(&D, &str) -> Result<u16, E>,
        E: std::fmt::Display,
    {
        for (device, name) in candidates {
            if !is_dualsense(&name) {
                continue;
            }
            match probe_channels(&device, &name) {
                Ok(4) => return Some((device, name)),
                Ok(channels) => {
                    tracing::debug!(name, channels, "haptics: skipping non-4-channel controller endpoint");
                }
                Err(error) => {
                    tracing::debug!(name, %error, "haptics: skipping unavailable controller endpoint");
                }
            }
        }
        None
    }

    /// The controller's endpoint: a render endpoint by its name, with 4 channels.
    unsafe fn find() -> windows::core::Result<Option<(IMMDevice, String)>> {
        // SAFETY: COM calls with parameters built here; the property and the
        // mix format are read, then freed.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let count = list.GetCount()?;
            let mut candidates = Vec::with_capacity(count as usize);
            for i in 0..count {
                let Ok(device) = list.Item(i) else {
                    continue;
                };
                let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
                    continue;
                };
                let Ok(mut value) = store.GetValue(&FRIENDLY_NAME) else {
                    continue;
                };
                let inner = &value.Anonymous.Anonymous;
                let name = if inner.vt == VT_LPWSTR && !inner.Anonymous.pwszVal.is_null() {
                    inner.Anonymous.pwszVal.to_string().unwrap_or_default()
                } else {
                    String::new()
                };
                let _ = PropVariantClear(&mut value);
                candidates.push((device, name));
            }
            Ok(select_endpoint(candidates, |device, _| {
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let format = client.GetMixFormat()?;
                if format.is_null() {
                    return Ok(0);
                }
                let channels = (*format).nChannels;
                CoTaskMemFree(Some(format as *const _));
                Ok::<u16, windows::core::Error>(channels)
            }))
        }
    }

    unsafe fn play(device: &IMMDevice, name: &str) -> windows::core::Result<()> {
        // SAFETY: COM calls with parameters built here; the render buffer is
        // written only between `GetBuffer` and `ReleaseBuffer`.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            if format.is_null() {
                tracing::warn!(name, "haptics: controller returned null mix format; retrying");
                return Ok(());
            }
            let f = *format;
            let float = f.wFormatTag == FLOAT_TAG
                || (f.wFormatTag == EXTENSIBLE_TAG && f.cbSize >= 22 && {
                    // WAVEFORMATEXTENSIBLE: SubFormat after the 18-byte header and 6 more bytes.
                    let sub = (format as *const u8)
                        .add(24)
                        .cast::<GUID>()
                        .read_unaligned();
                    sub == FLOAT_SUBTYPE
                });
            let channels = usize::from(f.nChannels);
            let rate = f.nSamplesPerSec;
            let bits = f.wBitsPerSample;
            let result =
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER_HNS, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            result?;
            if !(float && bits == 32 || !float && bits == 16) {
                tracing::warn!(
                    bits,
                    float,
                    "haptics: the controller's mix format is not 32-bit float or 16-bit; not played"
                );
                return Ok(());
            }
            if rate != RATE {
                tracing::warn!(
                    rate,
                    "haptics: the controller's rate is not 48 kHz; haptics will play off pitch"
                );
            }
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            let mut applied = crate::Feedback::current();
            let mut running = super::runs(applied.enabled(), SPEAKER.load(Ordering::Relaxed));
            if running {
                client.Start()?;
                set_playing(true);
            }
            tracing::info!(
                name,
                channels,
                rate,
                bits,
                buffer = size,
                "haptics: playing on the controller's channels 3 and 4, its speaker on 1 and 2"
            );
            let target = TARGET_FRAMES.min(size);
            let mut frames = vec![[0f32; 2]; size as usize];
            let mut speaker_frames = vec![[0f32; 2]; size as usize];
            let mut mixed = vec![0f32; size as usize * channels];
            let mut hum = Hum::default();
            let mut road = larp_triggers::road::Road::default();
            let mut knocks = larp_triggers::knocks::Knocks::default();
            let mut band = Band::new();
            // GIN TONIC AMERICA / VODKA 0.9.2's chain (`crate::gin_feel`), unless LARP_DS_GIN_FEEL=0.
            let gin = crate::gin_feel::enabled();
            let boost = crate::gin_feel::boost();
            let mut gin_band = crate::gin_feel::Band::new();
            let (mut rise, mut settle) = (crate::gin_feel::Rise::default(), crate::gin_feel::Rise::default());
            let mut strength = crate::gin_feel::Strength::new(boost);
            if gin {
                tracing::info!(boost, "haptics: GIN TONIC feel (felt engine rumble, limit without clipping, motors in the stream; LARP_HAPTICS_BOOST)");
            }
            let mut logged = Instant::now();
            let (mut played, mut starved) = (0u64, 0u64);
            let mut usb_polls = 0u32;
            while !STOPPING.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(3));
                if STOPPING.load(Ordering::Acquire) {
                    break;
                }
                usb_polls = usb_polls.wrapping_add(1);
                if usb_polls % 16 == 0
                    && crate::playstation::dualsense_transport() == Some(true)
                {
                    tracing::info!(
                        "haptics: DualSense switched to Bluetooth; leaving USB audio endpoint"
                    );
                    break;
                }
                let now = crate::Feedback::current();
                let run = super::runs(now.enabled(), SPEAKER.load(Ordering::Relaxed));
                if now != applied || run != running {
                    // What waits at the endpoint goes. The speaker's route stays while the stream does.
                    if running {
                        let _ = client.Stop();
                        let _ = client.Reset();
                    }
                    if run {
                        client.Start()?;
                    }
                    set_playing(run);
                    (applied, running) = (now, run);
                }
                if !running {
                    continue;
                }
                let padding = client.GetCurrentPadding()?;
                if padding >= target {
                    continue;
                }
                let want = (target - padding) as usize;
                let reset = LOG.load(Ordering::Relaxed) && logged.elapsed() >= Duration::from_secs(5);
                let (got_haptics, stats) = {
                    let mut guard = lock();
                    let Some(ring) = guard.as_mut() else {
                        return Ok(());
                    };
                    ring.trim(BACKLOG);
                    let got = ring.pop_into(&mut frames[..want]);
                    let stats = (ring.frames, ring.dropped, ring.peak);
                    if reset {
                        ring.frames = 0;
                        ring.dropped = 0;
                        ring.peak = 0.0;
                    }
                    (got, stats)
                };
                let speaker_enabled = SPEAKER.load(Ordering::Relaxed);
                let (got_speaker, speaker_peak) = if speaker_enabled {
                    let mut guard = lock_speaker();
                    let Some(ring) = guard.as_mut() else {
                        return Ok(());
                    };
                    ring.trim(BACKLOG);
                    let got = ring.pop_into(&mut speaker_frames[..want]);
                    let peak = ring.peak;
                    if reset {
                        ring.frames = 0;
                        ring.dropped = 0;
                        ring.peak = 0.0;
                    }
                    (got, peak)
                } else {
                    if let Some(ring) = lock_speaker().as_mut() {
                        ring.clear();
                    }
                    (0, 0.0)
                };
                let feels = applied.enabled();
                let motors = if feels { motors() } else { (0.0, 0.0) };
                let humming = motors != (0.0, 0.0);
                // GIN: the filter and the limit play out after the last sound.
                let draining = gin && gin_band.busy([motors.0, motors.1]);
                let got = got_haptics.max(got_speaker).max(if humming || draining || feels && (road.plays() || knocks.plays()) { want } else { 0 });
                // Nothing to play: let the endpoint run dry (it plays silence)
                // rather than add latency ahead of the next haptic sound.
                if got > 0 {
                    let data = render.GetBuffer(got as u32)?;
                    let mut gain = f32::from_bits(GAIN.load(Ordering::Relaxed));
                    let speaker_gain = if SPEAKER.load(Ordering::Relaxed) {
                        f32::from_bits(SPEAKER_GAIN.load(Ordering::Relaxed))
                    } else {
                        0.0
                    };
                    frames[got_haptics..got].fill([0.0; 2]);
                    at_strength(&mut frames[..got_haptics], crate::vibration::haptics_scale());
                    if feels {
                        knocks.add(&mut frames[..got], 1.0 / gain);
                        road.add(&mut frames[..got], 1.0 / gain);
                    }
                    if gin {
                        let boost = crate::gin_feel::boost();
                        let asked = [motors.0, motors.1];
                        for frame in &mut frames[..got] {
                            let x = rise.push(frame.map(|x| x * gain));
                            *frame = settle.push(strength.push(gin_band.push(x, asked), boost));
                        }
                        gain = 1.0;
                    } else {
                        hum.add(&mut frames[..got], motors, 1.0 / gain);
                    }
                    if !gin && BAND.load(Ordering::Relaxed) {
                        for frame in &mut frames[..got] {
                            *frame = band.push([frame[0] * gain, frame[1] * gain]);
                        }
                        gain = 1.0;
                    }
                    let out = &mut mixed[..got * channels];
                    interleave(
                        &frames[..got],
                        &speaker_frames[..got_speaker],
                        gain,
                        speaker_gain,
                        channels,
                        out,
                    );
                    if float {
                        std::ptr::copy_nonoverlapping(out.as_ptr(), data.cast::<f32>(), out.len());
                    } else {
                        let data = std::slice::from_raw_parts_mut(data.cast::<i16>(), out.len());
                        for (d, &s) in data.iter_mut().zip(out.iter()) {
                            *d = (s * 32767.0) as i16;
                        }
                    }
                    render.ReleaseBuffer(got as u32, 0)?;
                    played += got as u64;
                } else if padding == 0 {
                    starved += 1;
                }
                if LOG.load(Ordering::Relaxed) && logged.elapsed() >= Duration::from_secs(5) {
                    let secs = logged.elapsed().as_secs_f32();
                    tracing::info!(
                        mixer_frames_per_s = stats.0 as f32 / secs,
                        dropped = stats.1,
                        peak_db = 20.0 * stats.2.max(1e-9).log10(),
                        speaker_peak_db = 20.0 * speaker_peak.max(1e-9).log10(),
                        route6 = ROUTED.swap(0, Ordering::Relaxed),
                        played_per_s = played as f32 / secs,
                        starved,
                        "haptics: levels"
                    );
                    logged = Instant::now();
                    played = 0;
                    starved = 0;
                }
            }
            let _ = client.Stop();
            Ok(())
        }
    }

    /// The DualShock 4's audio, tried a few times on each connection: on a pad that will not take it the sounds stay
    /// on the main output.
    #[derive(Default)]
    pub(super) struct Ds4Tries {
        pad: Option<u64>,
        failed: u32,
    }

    impl Ds4Tries {
        const MAX: u32 = 3;

        pub(super) fn given_up(&self) -> Option<u64> {
            self.pad.filter(|_| self.failed >= Self::MAX)
        }

        /// Whether this was the last try on `pad`.
        pub(super) fn count(&mut self, pad: u64, worked: bool) -> bool {
            if self.pad != Some(pad) {
                *self = Self { pad: Some(pad), failed: 0 };
            }
            self.failed = if worked { 0 } else { self.failed + 1 };
            self.failed == Self::MAX
        }

        /// Plays while there is a pad to play on; `false` when there is none, or nobody asked.
        fn play(&mut self) -> bool {
            let Some(route) = crate::ds4_audio::route() else {
                return false;
            };
            let Some(link) = Ds4Stream::open(self.given_up()) else {
                return false;
            };
            let worked = play_ds4(&link, route.output);
            set_ds4_live(false);
            if self.count(link.id(), worked) {
                tracing::warn!("haptics: this DualShock 4 does not take Bluetooth audio; its sounds stay on the main output until it is connected again");
            }
            true
        }
    }

    /// The game's controller sounds on a DualShock 4 over Bluetooth, until it goes away, a DualSense comes or the
    /// game ends. `false` when the pad did not take them.
    fn play_ds4(link: &Ds4Stream, output: crate::ds4_audio::Output) -> bool {
        use crate::ds4_audio::{BLOCK, Stream};
        use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};

        struct TimerPeriod;
        impl Drop for TimerPeriod {
            fn drop(&mut self) {
                // SAFETY: balances `timeBeginPeriod` below.
                unsafe { timeEndPeriod(1) };
            }
        }

        const PERIOD: Duration = Duration::from_millis(16);
        const FAILED_MAX: u32 = 5;
        let here = || {
            !STOPPING.load(Ordering::Acquire)
                && link.connected()
                && crate::playstation::dualsense_transport().is_none()
        };

        // The pad's reader switches the audio on, with its next report.
        let asked = Instant::now();
        while !link.armed() {
            if !here() {
                return true;
            }
            if asked.elapsed() > Duration::from_secs(2) {
                tracing::warn!("haptics: the DualShock 4's audio could not be switched on");
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }

        // SAFETY: balanced by the guard's drop.
        unsafe { timeBeginPeriod(1) };
        let _timer = TimerPeriod;
        let mut stream = Stream::new();
        let mut frames = [[0f32; 2]; BLOCK];
        let (mut flowing, mut failed, mut sent) = (false, 0u32, 0u64);
        clear_rings();
        tracing::info!(?output, "haptics: playing the controller's sounds on the Bluetooth DualShock 4 (experimental, LARP_DS4_BT_AUDIO)");
        let mut next = Instant::now();
        while here() {
            let now = Instant::now();
            if next > now {
                super::rest_until(next, super::bluetooth_awake(true, true));
            } else if now - next > PERIOD * 4 {
                next = now;
            }
            next += PERIOD;
            let got = {
                let mut guard = lock_speaker();
                let Some(ring) = guard.as_mut() else {
                    return true;
                };
                ring.trim(BACKLOG);
                // Two reports' worth before it starts, whole ones while it goes on.
                flowing = ring.len >= if flowing { BLOCK } else { BLOCK * 2 };
                if flowing { ring.pop_into(&mut frames) } else { 0 }
            };
            frames[got..].fill([0.0; 2]);
            let gain = f32::from_bits(SPEAKER_GAIN.load(Ordering::Relaxed));
            let sound = std::array::from_fn(|i| soft_limit(frames[i][0] * gain));
            if link.send(&stream.next(&sound, output, link.length())) {
                failed = 0;
                sent += 1;
                // Only a pad that takes the stream gets the game's sounds.
                set_ds4_live(sent >= 3);
            } else {
                failed += 1;
                if failed >= FAILED_MAX && here() {
                    tracing::warn!(sent, "haptics: the DualShock 4 stopped taking audio reports");
                    // One that played for half a minute lost its link; it is tried again.
                    return sent > 2000;
                }
            }
        }
        true
    }

    fn play_bluetooth(link: &BluetoothHaptics) {
        use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};

        struct TimerPeriod(u32);
        impl Drop for TimerPeriod {
            fn drop(&mut self) {
                // SAFETY: balances `timeBeginPeriod` called when creating `self`.
                unsafe {
                    timeEndPeriod(self.0);
                }
            }
        }

        const PERIOD: Duration = Duration::from_nanos(1_000_000_000 * BT_BLOCK as u64 / RATE as u64);
        const FAILED_MAX: u32 = 20;

        let mut encoder = match larp_opus::Encoder::new(
            RATE,
            1,
            larp_opus::Application::RestrictedLowDelay,
        ) {
            Ok(mut enc) => {
                if let Err(err) = enc
                    .set_bitrate(BT_SPEAKER_BITRATE)
                    .and_then(|()| enc.set_vbr(false))
                {
                    tracing::warn!(
                        ?err,
                        "haptics: failed to configure Bluetooth Opus speaker encoder; continuing with haptics only"
                    );
                    None
                } else {
                    Some(enc)
                }
            }
            Err(err) => {
                tracing::warn!(
                    ?err,
                    "haptics: failed to initialize Bluetooth Opus speaker encoder; continuing with haptics only"
                );
                None
            }
        };

        // SAFETY: balanced by `_timer` drop.
        let _timer = {
            unsafe {
                timeBeginPeriod(1);
            }
            TimerPeriod(1)
        };

        let mut band = Band::new();
        let mut hum = Hum::default();
        let mut road = larp_triggers::road::Road::default();
        let mut knocks = larp_triggers::knocks::Knocks::default();
        let gin = crate::gin_feel::enabled();
        let mut gin_band = crate::gin_feel::Band::new();
        let (mut rise, mut settle) = (crate::gin_feel::Rise::default(), crate::gin_feel::Rise::default());
        let mut strength = crate::gin_feel::Strength::new(crate::gin_feel::boost());
        let mut resampler = SpeakerResampler::default();
        let mut frames = [[0f32; 2]; BT_BLOCK];
        let mut speaker_frames = [[0f32; 2]; BT_BLOCK];
        let mut speaker_mono = [0f32; BT_BLOCK];
        let mut speaker_480 = [0f32; BT_SPEAKER_FRAMES];
        let mut opus_buf = [0u8; 256];
        let (mut counter, mut failed, mut ticks) = (0u8, 0u32, 0u32);
        let mut flowing = false;
        let mut speaker_flowing = false;
        let mut speaker_tail = 0u32;
        let mut speaker_idle_reset = true;
        let mut logged = Instant::now();
        let (mut log_ticks, mut log_audio_pkts, mut log_failed) = (0u64, 0u64, 0u64);
        let initial_enabled = crate::Feedback::current().enabled();
        let initial_want_speaker = encoder.is_some()
            && SPEAKER.load(Ordering::Relaxed)
            && BT_SPEAKER.load(Ordering::Relaxed)
            && !link.headphones();
        let initial_run = super::runs(initial_enabled, initial_want_speaker);
        BLUETOOTH_STREAMING.store(initial_run, Ordering::Release);
        set_bt_speaker_live(initial_want_speaker);
        // Give the BT reader thread a brief window to send the `0x31` haptics-mode
        // and speaker-routing report before the first `0x32`/`0x35` stream packet.
        std::thread::sleep(Duration::from_millis(20));

        let short_waits = !std::env::var("LARP_DS_BT_WAIT_OPT").is_ok_and(|v| v.trim() == "0");
        let mut feedback = initial_run;
        let mut next = Instant::now();
        if encoder.is_some() && SPEAKER.load(Ordering::Relaxed) && BT_SPEAKER.load(Ordering::Relaxed)
        {
            tracing::info!(
                "haptics: playing on the Bluetooth DualSense's actuators (0x32) and speaker (0x35)"
            );
        } else {
            tracing::info!(
                "haptics: playing on the Bluetooth DualSense's actuators (report 0x32)"
            );
        }
        while failed < FAILED_MAX && !STOPPING.load(Ordering::Acquire) {
            let now = Instant::now();
            if next > now {
                super::rest_until(next, super::bluetooth_awake(feedback, short_waits));
            } else if now - next > PERIOD * 4 {
                next = now;
            }
            next += PERIOD;
            ticks = ticks.wrapping_add(1);
            log_ticks += 1;
            if ticks % 10 == 0
                && (!link.connected()
                    || crate::playstation::dualsense_transport() == Some(false))
            {
                break;
            }
            let enabled = crate::Feedback::current().enabled();
            let headphones = link.headphones();
            let want_speaker = encoder.is_some()
                && SPEAKER.load(Ordering::Relaxed)
                && BT_SPEAKER.load(Ordering::Relaxed)
                && !headphones;
            let run = super::runs(enabled, want_speaker);
            feedback = run;
            BLUETOOTH_STREAMING.store(run, Ordering::Release);
            set_bt_speaker_live(want_speaker && run);
            if !run {
                clear_rings();
                speaker_flowing = false;
                speaker_tail = 0;
                continue;
            }
            let got = {
                let mut guard = lock();
                let Some(ring) = guard.as_mut() else {
                    break;
                };
                ring.trim(BACKLOG);
                flowing = ring.len >= if flowing { 1 } else { BT_BLOCK * 3 / 2 };
                if flowing { ring.pop_into(&mut frames) } else { 0 }
            };
            frames[got..].fill([0.0; 2]);
            at_strength(&mut frames[..got], crate::vibration::haptics_scale());
            let mut gain = f32::from_bits(GAIN.load(Ordering::Relaxed));
            if enabled {
                knocks.add(&mut frames, 1.0 / gain);
                road.add(&mut frames, 1.0 / gain);
            }
            let samples = if gin {
                let boost = crate::gin_feel::boost();
                let asked = if enabled { motors() } else { (0.0, 0.0) };
                let asked = [asked.0, asked.1];
                let mut out = [0i8; crate::playstation::HAPTICS_SAMPLES];
                for (chunk, pair) in frames.chunks_exact_mut(BT_STEP).zip(out.chunks_exact_mut(2)) {
                    let mut last = [0.0; 2];
                    for frame in chunk {
                        let x = rise.push(frame.map(|v| v * gain));
                        last = settle.push(strength.push(gin_band.push(x, asked), boost));
                    }
                    for (sample, value) in pair.iter_mut().zip(last) {
                        *sample = (value.clamp(-1.0, 1.0) * 127.0).round() as i8;
                    }
                }
                gain = 1.0;
                let _ = gain;
                out
            } else {
                hum.add(&mut frames, if enabled { motors() } else { (0.0, 0.0) }, 1.0 / gain);
                bluetooth_samples(&mut band, &frames, gain)
            };

            let reset_log = LOG.load(Ordering::Relaxed) && logged.elapsed() >= Duration::from_secs(5);
            let mut speaker_peak = 0.0f32;
            let mut sent_audio = false;
            let pkt = if want_speaker {
                let got_speaker = {
                    let mut guard = lock_speaker();
                    let Some(ring) = guard.as_mut() else {
                        break;
                    };
                    ring.trim(BACKLOG);
                    speaker_flowing =
                        ring.len >= if speaker_flowing { 1 } else { BT_BLOCK * 3 / 2 };
                    let n = if speaker_flowing {
                        ring.pop_into(&mut speaker_frames)
                    } else {
                        0
                    };
                    speaker_peak = ring.peak;
                    if reset_log {
                        ring.frames = 0;
                        ring.dropped = 0;
                        ring.peak = 0.0;
                    }
                    n
                };
                let encode_audio = if got_speaker > 0 {
                    let spk_gain = f32::from_bits(SPEAKER_GAIN.load(Ordering::Relaxed));
                    for (dst, src) in speaker_mono[..got_speaker]
                        .iter_mut()
                        .zip(&speaker_frames[..got_speaker])
                    {
                        *dst = soft_limit(src[0] * spk_gain);
                    }
                    speaker_mono[got_speaker..].fill(0.0);
                    speaker_tail = BT_SPEAKER_TAIL;
                    speaker_idle_reset = false;
                    true
                } else if speaker_tail > 0 {
                    speaker_tail -= 1;
                    speaker_mono.fill(0.0);
                    true
                } else {
                    if !speaker_idle_reset {
                        resampler.reset();
                        if let Some(enc) = encoder.as_mut() {
                            let _ = enc.reset_state();
                        }
                        speaker_idle_reset = true;
                    }
                    false
                };
                if encode_audio
                    && let Some(enc) = encoder.as_mut()
                {
                    resampler.process(&speaker_mono, &mut speaker_480);
                    match enc.encode_float(&speaker_480, BT_SPEAKER_FRAMES, &mut opus_buf) {
                        Ok(len @ 1..=BT_SPEAKER_FRAME_MAX) => {
                            sent_audio = true;
                            bluetooth_audio_report(
                                0x35,
                                counter & 0x0F,
                                counter,
                                Some(&samples),
                                &opus_buf[..len],
                                link.length(),
                            )
                        }
                        Ok(_) => haptics_report(counter, &samples, link.length()),
                        Err(err) => {
                            tracing::warn!(
                                ?err,
                                "haptics: Bluetooth Opus encode failed; disabling BT speaker"
                            );
                            encoder = None;
                            set_bt_speaker_live(false);
                            haptics_report(counter, &samples, link.length())
                        }
                    }
                } else {
                    haptics_report(counter, &samples, link.length())
                }
            } else {
                if let Some(ring) = lock_speaker().as_mut() {
                    ring.clear();
                    if reset_log {
                        ring.frames = 0;
                        ring.dropped = 0;
                        ring.peak = 0.0;
                    }
                }
                speaker_flowing = false;
                speaker_tail = 0;
                if !speaker_idle_reset {
                    resampler.reset();
                    if let Some(enc) = encoder.as_mut() {
                        let _ = enc.reset_state();
                    }
                    speaker_idle_reset = true;
                }
                haptics_report(counter, &samples, link.length())
            };
            if sent_audio {
                log_audio_pkts += 1;
            }
            if link.send(&pkt) {
                failed = 0;
            } else {
                failed += 1;
                log_failed += 1;
            }
            counter = counter.wrapping_add(1);
            if reset_log {
                let secs = logged.elapsed().as_secs_f32();
                tracing::info!(
                    bt_ticks_per_s = log_ticks as f32 / secs,
                    bt_audio_packets_per_s = log_audio_pkts as f32 / secs,
                    failed = log_failed,
                    speaker_peak_db = 20.0 * speaker_peak.max(1e-9).log10(),
                    route6 = ROUTED.swap(0, Ordering::Relaxed),
                    headphones,
                    "haptics: bluetooth levels"
                );
                logged = Instant::now();
                log_ticks = 0;
                log_audio_pkts = 0;
                log_failed = 0;
            }
        }
        set_bt_speaker_live(false);
        BLUETOOTH_STREAMING.store(false, Ordering::Release);
        if failed >= FAILED_MAX {
            tracing::warn!("haptics: the Bluetooth DualSense stopped taking haptics reports");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_route_stub_moves_only_marked_slots_to_the_pad_speaker() {
        use std::sync::atomic::{AtomicU8, Ordering};
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        let mut voice = [0u8; 0x530];
        // SAFETY: a fresh executable page of our own.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE).cast::<u8>();
            assert!(!page.is_null());
            let stub = page as usize;
            let mask = AtomicU8::new((1 << 0) | (1 << 1) | (1 << 7)); // routes 107, 108, 114
            let code = phone_route_stub(mask.as_ptr() as usize, stub + 128);
            page.copy_from_nonoverlapping(code.as_ptr(), code.len());
            // back: mov eax, edi; ret
            page.add(128).copy_from_nonoverlapping([0x89, 0xf8, 0xc3].as_ptr(), 3);
            // push rsi; push rdi; mov rsi, rcx; mov rax, stub; call rax; pop rdi; pop rsi; ret
            let mut wrap = vec![0x56, 0x57, 0x48, 0x89, 0xce, 0x48, 0xb8];
            wrap.extend_from_slice(&(stub as u64).to_le_bytes());
            wrap.extend_from_slice(&[0xff, 0xd0, 0x5f, 0x5e, 0xc3]);
            page.add(192).copy_from_nonoverlapping(wrap.as_ptr(), wrap.len());
            let call: unsafe extern "system" fn(*const u8) -> i32 = std::mem::transmute(stub + 192);
            for (route, expect) in [(106u8, 106i32), (107, 6), (108, 6), (109, 109), (113, 113), (114, 6), (115, 115), (2, 2), (0xfe, -2)] {
                voice[0x52e] = route;
                assert_eq!(call(voice.as_ptr()), expect, "route={route}");
            }
            mask.store(0, Ordering::Relaxed);
            for route in [107u8, 108, 114] {
                voice[0x52e] = route;
                assert_eq!(call(voice.as_ptr()), i32::from(route));
            }
            let _ = VirtualFree(page.cast(), 0, MEM_RELEASE);
        }
    }

    #[test]
    fn the_bluetooth_stream_sleeps_for_most_of_a_wait() {
        use std::time::{Duration, Instant};
        assert_eq!(bluetooth_awake(true, true), Duration::from_micros(300));
        assert_eq!(bluetooth_awake(false, true), Duration::ZERO, "nothing goes out: nothing to be in time for");
        assert_eq!([true, false].map(|feedback| bluetooth_awake(feedback, false)), [Duration::from_millis(1); 2], "as before");

        let awake = bluetooth_awake(true, true);
        let mut looked: Vec<Duration> = (0..41)
            .map(|_| {
                let next = Instant::now() + Duration::from_millis(5);
                let looked = rest_until(next, awake);
                assert!(Instant::now() >= next, "never before its time");
                looked
            })
            .collect();
        looked.sort_unstable();
        assert!(looked[20] <= awake + Duration::from_micros(100), "{:?}", looked[20]);
        // Late already: it goes on at once.
        let (began, late) = (Instant::now(), Instant::now() - Duration::from_millis(1));
        rest_until(late, awake);
        assert!(began.elapsed() < Duration::from_millis(50));
    }

    #[test]
    fn the_motors_hum_on_the_actuators_only_while_they_run() {
        let mut hum = Hum::default();
        let mut frames = [[0.0f32; 2]; 480];
        assert!(!hum.add(&mut frames, (0.0, 0.0), 1.0));
        assert!(frames.iter().all(|f| *f == [0.0, 0.0]));
        assert!(hum.add(&mut frames, (1.0, 0.0), 0.5));
        let peak = |c: usize| frames.iter().fold(0f32, |m, f| m.max(f[c].abs()));
        assert!((peak(0) - Hum::LEVEL * 0.5).abs() < 0.01);
        assert_eq!(peak(1), 0.0);
        assert_eq!(hum.t, 480 % (RATE / 20));
        assert!(!hum.add(&mut frames, (0.0, 0.0), 1.0));
        assert_eq!(hum.t, 0);
    }

    #[test]
    fn set_motors_keeps_the_high_bytes_heavy_first() {
        set_motors((0xFF00, 0x8000));
        let (heavy, light) = motors();
        assert_eq!(heavy, 1.0);
        assert!((light - 128.0 / 255.0).abs() < 1e-6);
        set_motors((0, 0));
        assert_eq!(motors(), (0.0, 0.0));
    }

    #[test]
    fn each_link_streams_on_its_own_flag() {
        BLUETOOTH_STREAMING.store(true, Ordering::Release);
        assert!(streaming(true));
        BLUETOOTH_STREAMING.store(false, Ordering::Release);
        assert!(!streaming(true));
    }

    #[test]
    fn bluetooth_samples_are_band_limited_signed_bytes_every_sixteenth_frame() {
        let mut band = crate::band::Band::new();
        let quiet = [[0.0f32; 2]; BT_BLOCK];
        assert_eq!(bluetooth_samples(&mut band, &quiet, 4.0), [0; crate::playstation::HAPTICS_SAMPLES]);
        let loud = [[1.0f32, -1.0]; BT_BLOCK];
        let mut last = [0i8; crate::playstation::HAPTICS_SAMPLES];
        for _ in 0..4 {
            last = bluetooth_samples(&mut band, &loud, 1.0);
        }
        // Soft-knee limiting at 1.0 yields ~0.94 (119/127) without hard clipping.
        assert!(last.chunks_exact(2).all(|pair| pair[0] >= 115 && pair[1] <= -115));
        assert_eq!(BT_BLOCK, 512);
    }

    #[test]
    fn soft_limit_is_linear_below_knee_and_bounded_above() {
        assert_eq!(soft_limit(0.0), 0.0);
        assert_eq!(soft_limit(0.5), 0.5);
        assert_eq!(soft_limit(-0.75), -0.75);
        let hot = soft_limit(2.0);
        assert!(hot > 0.9 && hot < 1.0);
        assert_eq!(soft_limit(f32::NAN), 0.0);
    }

    #[test]
    fn with_the_ps5_gain_in_the_title_ours_defaults_to_pc_dualsense_level() {
        assert_eq!(default_gain_db(true), PS5_GAIN_DEFAULT_DB);
        assert_eq!(default_gain_db(false), DEFAULT_GAIN_DB);
        assert!((decibels_to_gain(None, default_gain_db(true)) - 10f32.powf(PS5_GAIN_DEFAULT_DB / 20.0)).abs() < 1e-6);
        assert!((decibels_to_gain(Some("6"), default_gain_db(true)) - 10f32.powf(0.3)).abs() < 1e-6);
    }

    #[test]
    fn haptics_yield_to_the_mod_once_it_is_planned() {
        assert!(!yields_to_mod());
        defer_to_mod();
        assert!(yields_to_mod());
    }

    #[test]
    fn the_mod_is_known_by_both_of_its_file_names() {
        assert!(DUALSENSE_MOD.contains(&"dualsense-ps5.dll"));
        assert!(DUALSENSE_MOD.contains(&"dualsense_ps5.dll"));
    }

    #[test]
    fn the_saved_haptics_gain_reaches_the_pad_in_decibels() {
        assert_eq!(GAIN_DB_RANGE, -24.0..=24.0);
        assert_eq!(gain_from_text(Some("-6")), 10f32.powf(-6.0 / 20.0));
        assert_eq!(gain_from_text(Some("12")), 10f32.powf(12.0 / 20.0));
        assert_eq!(gain_from_text(Some("-30")), 10f32.powf(-24.0 / 20.0));
        assert_eq!(gain_from_text(Some("30")), 10f32.powf(24.0 / 20.0));
        assert_eq!(gain_from_text(None), 10f32.powf(DEFAULT_GAIN_DB / 20.0));
    }

    #[test]
    fn ring_keeps_order_and_drops_oldest() {
        let mut r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0]);
        r.push(&[4.0, 5.0], &[-4.0, -5.0]);
        assert_eq!(r.dropped, 1);
        assert_eq!(r.frames, 2);
        assert_eq!(r.peak, 5.0);
        let mut out = [[0.0; 2]; 8];
        assert_eq!(r.pop_into(&mut out), 4);
        assert_eq!(
            out[..4],
            [[2.0, -2.0], [3.0, -3.0], [4.0, -4.0], [5.0, -5.0]]
        );
        assert_eq!(r.pop_into(&mut out), 0);
        r.push(&[1.0, 2.0, 3.0], &[0.0; 3]);
        r.trim(1);
        assert_eq!(r.pop_into(&mut out), 1);
        assert_eq!(out[0], [3.0, 0.0]);
    }

    #[test]
    fn interleaves_on_channels_3_and_4() {
        let mut out = [9.0f32; 8];
        interleave(&[[0.1, -0.2], [0.5, 0.9]], &[], 2.0, 1.0, 4, &mut out);
        assert_eq!(out, [0.0, 0.0, 0.2, -0.4, 0.0, 0.0, 1.0, 1.0]);
        // Fewer than 4 channels: nothing is played.
        let mut out = [9.0f32; 4];
        interleave(&[[0.1, 0.2], [0.3, 0.4]], &[], 1.0, 1.0, 2, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn endpoint_names() {
        assert!(player::is_dualsense(
            "Speakers (DualSense Wireless Controller)"
        ));
        assert!(player::is_dualsense("Speakers (Wireless Controller)"));
        assert!(!player::is_dualsense("Speakers (Realtek(R) Audio)"));
    }

    #[test]
    fn endpoint_selection_skips_failing_and_stereo_endpoints_to_reach_usb_4ch() {
        let candidates = vec![
            (0u32, "Speakers (Realtek(R) Audio)".to_owned()),
            (1u32, "Speakers (Wireless Controller)".to_owned()),
            (2u32, "Headset (Wireless Controller)".to_owned()),
            (3u32, "Speakers (DualSense Wireless Controller)".to_owned()),
        ];
        let picked = player::select_endpoint(candidates, |&id, _| match id {
            1 => Err("AUDCLNT_E_DEVICE_INVALIDATED"),
            2 => Ok(2),
            3 => Ok(4),
            other => panic!("non-DualSense endpoint {other} should not be probed"),
        });
        assert_eq!(
            picked,
            Some((3u32, "Speakers (DualSense Wireless Controller)".to_owned()))
        );

        // When every matching candidate fails or is non-4-channel, returns None cleanly.
        let none = player::select_endpoint(
            vec![
                (10u32, "Speakers (Wireless Controller)".to_owned()),
                (11u32, "Headset (DualSense Wireless Controller)".to_owned()),
            ],
            |&id, _| if id == 10 { Err("unavailable") } else { Ok(2) },
        );
        assert_eq!(none, None);
    }

    #[test]
    fn wake_player_interrupts_reconnect_wait_promptly() {
        use std::time::{Duration, Instant};

        let seq = wake_seq();
        let waker = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(20));
            wake_player();
        });
        let started = Instant::now();
        wait_for_retry(seq, Duration::from_secs(3));
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "retry wait should wake promptly on USB reconnect or shutdown"
        );
        waker.join().unwrap();
    }

    #[test]
    fn disabling_and_reenabling_haptics_updates_mixer_capture() {
        let old = ENABLED.load(Ordering::Acquire);
        for on in [false, true] {
            set_haptics(on);
            assert_eq!(ENABLED.load(Ordering::Acquire), on);
        }
        set_haptics(old);
    }

    #[test]
    fn dualsense_off_disables_even_explicit_ps5_feel() {
        use crate::playstation::Mode;

        assert!(!super::ps5_feel_enabled(Mode::Off, Some("1"), || panic!("no pad probe while disabled")));
        assert!(super::ps5_feel_enabled(Mode::Auto, Some("1"), || false));
        assert!(super::ps5_feel_enabled(Mode::Auto, None, || true));
        assert!(!super::ps5_feel_enabled(Mode::Auto, None, || false));
    }

    #[test]
    fn haptics_env_parser_trims_whitespace() {
        assert_eq!(parse_haptics_setting(None), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("")), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("   ")), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("0")), HapticsSetting::Off);
        // Windows cmd `set LARP_DS_HAPTICS=0 && ...` leaves a trailing space.
        assert_eq!(parse_haptics_setting(Some("0 ")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some(" off ")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("FALSE")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("1")), HapticsSetting::ForceOn);
        assert_eq!(parse_haptics_setting(Some("1 ")), HapticsSetting::ForceOn);
        assert_eq!(parse_haptics_setting(Some(" true ")), HapticsSetting::ForceOn);
    }

    #[test]
    fn gain_from_text_clamps_to_safe_range_and_falls_back_on_invalid_input() {
        let db = |v: f32| 10f32.powf(v / 20.0);
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(close(gain_from_text(Some("40")), db(24.0)));
        assert!(close(gain_from_text(Some("-100")), db(-24.0)));
        assert!(close(gain_from_text(Some(" 8 ")), db(8.0)));
        assert!(close(gain_from_text(Some("20")), db(20.0)));
        assert!(close(gain_from_text(Some("0")), 1.0));
        for junk in [None, Some(""), Some("x"), Some("NaN"), Some("inf")] {
            assert!(close(gain_from_text(junk), db(DEFAULT_GAIN_DB)), "{junk:?}");
        }
    }

    #[test]
    fn trigger_gain_takes_nothing_away_unasked_and_rejects_nonfinite_levels() {
        for raw in [None, Some(""), Some("bad"), Some("NaN"), Some("inf"), Some("-inf")] {
            assert_eq!(trigger_gain(raw), 1.0, "{raw:?}");
        }
        for (value, gain) in [("-1", 0.0), ("0", 0.0), (" 0.25 ", 0.25), ("1", 1.0), ("2", 1.0)] {
            assert_eq!(trigger_gain(Some(value)), gain);
        }
    }

    #[test]
    fn untouched_triggers_start_at_their_full_strength() {
        use crate::vibration;
        if !crate::alone(concat!(module_path!(), "::untouched_triggers_start_at_their_full_strength"), &[]) {
            return;
        }
        start_trigger_rumble();
        assert_eq!(vibration::trigger_strength(), 100.0);
        assert_eq!(vibration::vehicle_trigger(0.55), 0.55);
        // What the player chose is what counts, live and at the next start.
        vibration::set_strength(vibration::TRIGGER_KEY, 60.0);
        start_trigger_rumble();
        assert_eq!(vibration::trigger_strength(), 60.0);
    }

    #[test]
    fn startup_gain_reaches_both_impulse_triggers_only() {
        use crate::vibration;
        if !crate::alone(concat!(module_path!(), "::startup_gain_reaches_both_impulse_triggers_only"), &[("LARP_TRIGGER_RUMBLE_GAIN", &"0.5")]) {
            return;
        }
        vibration::set_strength(vibration::STRENGTH_KEY, 50.0);
        vibration::set_strength(vibration::TRIGGER_KEY, 80.0);
        start_trigger_rumble();
        assert_eq!(vibration::trigger_strength(), 40.0);
        assert!((vibration::vehicle_trigger(0.55) - 0.22).abs() < 1e-6);
        assert_eq!(vibration::vehicle_trigger(0.0), 0.0);
        assert_eq!(vibration::game_levels([1.0, 0.5, 1.0, 0.5]), [0.5, 0.25, 0.4, 0.2]);
        assert_eq!(vibration::haptics_scale(), 0.5);
        vibration::set_strength(vibration::TRIGGER_KEY, 0.0);
        assert_eq!(vibration::vehicle_trigger(1.0), 0.0);
    }

    #[test]
    fn nonzero_title_strength_and_trigger_gain_do_not_rescale_game_rumble_or_dualsense_audio() {
        use crate::{Feedback, feedback, vibration};

        if !crate::alone(concat!(module_path!(), "::nonzero_title_strength_and_trigger_gain_do_not_rescale_game_rumble_or_dualsense_audio"), &[]) {
            return;
        }
        // The title has already scaled these samples. Only the F1 grips slider
        // applies here, independently of the synthetic Xbox trigger motors.
        vibration::set_strength(vibration::STRENGTH_KEY, 50.0);
        let held = Feedback::current().motors(123, 456);
        for strength in 1..=10 {
            feedback::set_strength(strength);
            vibration::set_strength(vibration::TRIGGER_KEY, (10 - strength) as f32 * 10.0);
            assert_eq!(held.speeds(), (123, 456));
            let mut audio = [[0.75, -0.25]];
            at_strength(&mut audio, vibration::haptics_scale());
            assert_eq!(audio, [[0.375, -0.125]]);
            assert_eq!(vibration::game_levels([0.75, 0.25, 0.0, 0.0]), [0.375, 0.125, 0.0, 0.0]);
        }
    }

    #[test]
    fn title_slider_mutes_all_feedback_and_discards_pending_data() {
        use crate::Feedback;
        use crate::feedback::set_strength as apply;

        // The settings, the audio ring and the triggers' gate are the process's. This opens no pad.
        if !crate::alone(concat!(module_path!(), "::title_slider_mutes_all_feedback_and_discards_pending_data"), &[("LARP_DS_TRIGGERS", &"1")]) {
            return;
        }
        use crate::playstation;

        apply(10);
        let original = Feedback::current();
        let motors = original.motors(10, 20);
        assert_eq!(motors.speeds(), (10, 20));
        let mut ring = Ring::new(8);
        ring.push(&[1.0], &[1.0]);
        *lock() = Some(ring);
        let active = playstation::Triggers { left: [0x21; 11], right: [0; 11] };
        playstation::keep(original, active);
        assert_eq!(playstation::triggers(), active);

        apply(0);
        assert_eq!(motors.speeds(), (0, 0));
        assert_eq!(lock().as_ref().unwrap().len, 0);
        assert_eq!(playstation::triggers(), playstation::Triggers::default());
        playstation::keep(Feedback::current(), active);
        apply(1);
        // A late event from before the mute must also stay silent.
        playstation::keep(original, active);
        assert_eq!(playstation::triggers(), playstation::Triggers::default());
        assert_eq!(motors.speeds(), (0, 0));
        let resumed = Feedback::current();
        assert_eq!(resumed.motors(10, 20).speeds(), (10, 20));
        playstation::keep(resumed, active);
        assert_eq!(playstation::triggers(), active);
    }

    #[test]
    fn the_speaker_plays_on_when_the_strength_is_0() {
        assert!(runs(true, false) && runs(true, true));
        assert!(runs(false, true), "the speaker is no vibration");
        assert!(!runs(false, false), "nothing to play");
    }

    #[test]
    fn speaker_plays_on_channels_1_and_2_beside_the_haptics() {
        let mut out = [9.0f32; 12];
        interleave(
            &[[0.1, -0.2]],
            &[[0.25, 0.25], [-0.5, -0.5], [0.8, 0.8]],
            2.0,
            2.0,
            4,
            &mut out,
        );
        assert_eq!(
            out,
            [0.5, 0.5, 0.2, -0.4, -1.0, -1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0]
        );
        let mut out = [9.0f32; 4];
        interleave(&[], &[[0.3, 0.3], [0.4, 0.4]], 1.0, 1.0, 2, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn speaker_gain_defaults_to_unity_and_clamps() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(close(speaker_gain_from_text(None), 1.0));
        assert!(close(speaker_gain_from_text(Some("junk")), 1.0));
        assert!(close(speaker_gain_from_text(Some(" -6 ")), 10f32.powf(-6.0 / 20.0)));
        assert!(close(speaker_gain_from_text(Some("90")), 10f32.powf(24.0 / 20.0)));
    }

    #[repr(C, align(16))]
    struct FakeGroup([u8; GROUP_SIZE]);

    fn mono_from(channels: usize) -> Vec<[f32; 2]> {
        let buffers: Vec<Vec<f32>> = (0..channels)
            .map(|c| {
                (0..FRAME)
                    .map(|i| {
                        let base = if c == 2 { 0.9 } else { 0.01 * (c as f32 + 1.0) };
                        base - i as f32 * 1e-4
                    })
                    .collect()
            })
            .collect();
        let mut group = Box::new(FakeGroup([0; GROUP_SIZE]));
        for (c, buffer) in buffers.iter().enumerate() {
            let at = GROUP_BUFFERS + c * 8;
            group.0[at..at + 8].copy_from_slice(&(buffer.as_ptr() as u64).to_le_bytes());
        }
        group.0[GROUP_CHANNELS..GROUP_CHANNELS + 4]
            .copy_from_slice(&(channels as u32).to_le_bytes());
        let mut ring = Ring::new(RING);
        unsafe { take_mono(group.0.as_ptr() as usize, &mut ring) };
        let mut out = vec![[0f32; 2]; RING];
        let got = ring.pop_into(&mut out);
        out.truncate(got);
        out
    }

    #[test]
    fn pad_take_sends_channel_zero_to_both_sides_whatever_the_width() {
        for channels in [2, 6, 8] {
            let frames = mono_from(channels);
            assert_eq!(frames.len(), FRAME, "{channels} channels");
            for (i, frame) in frames.iter().enumerate() {
                let first = 0.01 - i as f32 * 1e-4;
                assert_eq!(*frame, [first, first], "{channels} channels, frame {i}");
            }
        }
    }

    #[test]
    fn pad_take_skips_an_empty_group() {
        assert!(mono_from(0).is_empty());
        let mut group = Box::new(FakeGroup([0; GROUP_SIZE]));
        group.0[GROUP_CHANNELS..GROUP_CHANNELS + 4].copy_from_slice(&2u32.to_le_bytes());
        let mut ring = Ring::new(RING);
        unsafe { take_mono(group.0.as_ptr() as usize, &mut ring) };
        assert_eq!(ring.len, 0);
    }

    const ROUTE_AT: usize = 0x7ff6_1234_5670;
    const SEND_AT: usize = 0x1_44de_7800;
    const CASE_AT: usize = 0x1_44de_6fbc;

    #[test]
    fn selector_six_is_the_exact_send_sequence() {
        let c = selector_six(ROUTE_AT, SEND_AT, CASE_AT);
        let expected: Vec<u8> = [
            &[0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51][..],
            &[0x48, 0x83, 0xec, 0x48],
            &[0xc5, 0xf8, 0x11, 0x44, 0x24, 0x20],
            &[0xc5, 0xf8, 0x11, 0x4c, 0x24, 0x30],
            &[0x48, 0xb8],
            &(ROUTE_AT as u64).to_le_bytes(),
            &[0x8b, 0x08],
            &[0xc5, 0xca, 0x58, 0xce],
            &[0x49, 0x89, 0xf8],
            &[0x45, 0x31, 0xc9],
            &[0x48, 0xb8],
            &(SEND_AT as u64).to_le_bytes(),
            &[0xff, 0xd0],
            &[0xc5, 0xf8, 0x10, 0x44, 0x24, 0x20],
            &[0xc5, 0xf8, 0x10, 0x4c, 0x24, 0x30],
            &[0x48, 0x83, 0xc4, 0x48],
            &[0x41, 0x59, 0x41, 0x58, 0x5a, 0x59, 0x58],
            &[0xff, 0x25, 0, 0, 0, 0],
            &(CASE_AT as u64).to_le_bytes(),
        ]
        .concat();
        assert_eq!(c.len(), SELECTOR_SIX_LEN);
        assert_eq!(c[..], expected[..]);
    }

    #[test]
    fn selector_six_keeps_the_stack_and_registers_whole() {
        let c = selector_six(ROUTE_AT, SEND_AT, CASE_AT);
        let pushes = [&c[0..1], &c[1..2], &c[2..3], &c[3..5], &c[5..7]];
        let pops = [&c[73..75], &c[75..77], &c[77..78], &c[78..79], &c[79..80]];
        let reg = |code: &[u8], op: u8| match code {
            [r] => (false, r - op),
            [0x41, r] => (true, r - op),
            other => panic!("not a push or pop: {other:02x?}"),
        };
        let pushed: Vec<_> = pushes.iter().map(|code| reg(code, 0x50)).collect();
        let mut popped: Vec<_> = pops.iter().map(|code| reg(code, 0x58)).collect();
        popped.reverse();
        assert_eq!(pushed, popped);
        assert_eq!(
            pushed,
            [(false, 0), (false, 1), (false, 2), (true, 0), (true, 1)]
        );
        let frame = usize::from(c[10]);
        assert_eq!(c[7..10], [0x48, 0x83, 0xec]);
        assert_eq!(c[69..72], [0x48, 0x83, 0xc4]);
        assert_eq!(usize::from(c[72]), frame);
        assert_eq!((pushed.len() * 8 + frame) % 16, 0);
        for (save, load) in [(11, 57), (17, 63)] {
            assert_eq!(c[save + 2], 0x11);
            assert_eq!(c[load + 2], 0x10);
            assert_eq!(c[save + 3..save + 6], c[load + 3..load + 6]);
            let disp = usize::from(c[save + 5]);
            assert!(disp >= 0x20, "a save inside the callee's shadow space");
            assert!(disp + 16 <= frame, "a save outside the frame");
        }
        assert!(c[22].abs_diff(c[16]) >= 16);
        assert_eq!(i32::from_le_bytes(c[82..86].try_into().unwrap()), 0);
    }

    #[test]
    fn route_six_branch_reaches_only_within_rel32() {
        let at = 0x1_44de_6bc0usize;
        assert_eq!(
            branch_to(at, 0x1_44de_6fbc),
            Some([0x0f, 0x84, 0xf6, 0x03, 0x00, 0x00])
        );
        assert_eq!(&ROUTE6_BRANCH_BYTES, &branch_to(0x4de_6bc0, ROUTE6_CASE).unwrap());
        let below = at - 0x4000_0000;
        let je = branch_to(at, below).unwrap();
        assert_eq!(je[..2], [0x0f, 0x84]);
        let rel = i32::from_le_bytes(je[2..].try_into().unwrap());
        assert_eq!(at as i64 + 6 + i64::from(rel), below as i64);
        assert!(branch_to(at, at + 6 + i32::MAX as usize + 1).is_none());
        assert!(branch_to(at, at + 6 - i32::MAX as usize - 2).is_none());
    }

    #[test]
    fn radio_stub_is_laid_out_as_written() {
        let (at, flag, back) = (0x1_0000_0060usize, 0x1_0000_0048usize, 0x1_40b9_a3c6usize);
        let c = radio_stub(at, flag, back, 6).unwrap();
        assert_eq!(c[..9], RADIO_GROUP_STORE_BYTES);
        let disp = i32::from_le_bytes(c[11..15].try_into().unwrap()) as i64;
        assert_eq!(at as i64 + 19 + disp, flag as i64);
        assert_eq!((c[19], 21 + c[20] as usize), (0x74, 30));
        assert_eq!(c[21..30], RADIO_ROUTE_STORE);
        assert_eq!(c[30..36], [0xff, 0x25, 0, 0, 0, 0]);
        assert_eq!(
            u64::from_le_bytes(c[36..44].try_into().unwrap()),
            back as u64
        );
        assert_eq!(RADIO_GROUP_STORE_NEXT, RADIO_GROUP_STORE + RADIO_GROUP_STORE_BYTES.len());
        assert!(radio_stub(0x1_0000_0000, 0x4_0000_0000, back, 6).is_none());
        let alone = radio_stub(at, flag, back, RADIO_ALONE).unwrap();
        assert_eq!((alone[..29] == c[..29], alone[29], alone[30..] == c[30..]), (true, 0x7e, true));
    }

    #[test]
    fn each_emitter_restarts_once_per_change() {
        let mut seen = Vec::new();
        assert!(!radio_needs_restart(&mut seen, 0x10, 0));
        assert!(radio_needs_restart(&mut seen, 0x10, 1));
        assert!(!radio_needs_restart(&mut seen, 0x10, 1));
        assert!(radio_needs_restart(&mut seen, 0x20, 1));
        assert!(radio_needs_restart(&mut seen, 0x10, 2));
        assert!(!radio_needs_restart(&mut seen, 0x10, 2));
        for e in 0..100 {
            radio_needs_restart(&mut seen, 0x1000 + e, 2);
        }
        assert_eq!(seen.len(), RADIO_SEEN_MAX);
    }

    #[test]
    fn route_rewrite_and_jump_table_are_the_build_s() {
        assert_eq!(ROUTE_REWRITE_BYTES[0], 0xbf);
        assert_eq!(u32::from_le_bytes(ROUTE_REWRITE_BYTES[1..5].try_into().unwrap()), 2);
        let rel = i32::from_le_bytes(ROUTE_REWRITE_BYTES[6..].try_into().unwrap());
        assert_eq!(ROUTE_REWRITE as i64 + 10 + i64::from(rel), ROUTE_REWRITE_NEXT as i64);
        let rel = i32::from_le_bytes(PAD_HAPTICS_TAIL_BYTES[1..].try_into().unwrap());
        assert_eq!(PAD_HAPTICS_TAIL as i64 + 5 + i64::from(rel), REGISTER_GROUP as i64);
        assert_eq!((ROUTE_SPEAKER, ROUTE_HAPTICS), (6, 7));
    }

    static FAKE_CREATED: AtomicU32 = AtomicU32::new(0);
    static FAKE_REGISTERED: AtomicUsize = AtomicUsize::new(0);
    static FAKE_GROUPS: AtomicUsize = AtomicUsize::new(0);

    const FAKE_PAD_ID: u32 = 23;

    unsafe extern "system" fn fake_create(
        _manager: usize,
        name: *const u8,
        channels: u32,
        _a: u8,
        _b: u8,
        _c: i32,
    ) -> usize {
        let name = unsafe { std::ffi::CStr::from_ptr(name.cast()) };
        assert_eq!(name, c"Pad");
        assert_eq!(channels, 2);
        FAKE_CREATED.fetch_add(1, Ordering::SeqCst);
        FAKE_GROUPS.load(Ordering::SeqCst) + FAKE_PAD_ID as usize * GROUP_SIZE
    }

    unsafe extern "system" fn fake_register(_manager: usize, group: usize) -> usize {
        FAKE_REGISTERED.store(group, Ordering::SeqCst);
        0
    }

    fn fake_manager(count: u32, capacity: u32, groups: usize) -> Vec<u64> {
        let mut manager = vec![0u64; REGISTERED_COUNT / 8 + 1];
        let bytes = unsafe {
            std::slice::from_raw_parts_mut(manager.as_mut_ptr().cast::<u8>(), manager.len() * 8)
        };
        bytes[GROUP_CAPACITY..GROUP_CAPACITY + 4].copy_from_slice(&capacity.to_le_bytes());
        bytes[GROUP_COUNT..GROUP_COUNT + 4].copy_from_slice(&count.to_le_bytes());
        bytes[GROUPS..GROUPS + 8].copy_from_slice(&(groups as u64).to_le_bytes());
        manager
    }

    #[test]
    fn pad_route_starts_unset_and_follows_the_pad_group() {
        if !crate::alone(concat!(module_path!(), "::pad_route_starts_unset_and_follows_the_pad_group"), &[]) {
            return;
        }
        assert_eq!(PAD_ROUTE.load(Ordering::SeqCst), u32::MAX);
        assert_eq!(PAD_CHANNELS, 2);
        let route_slot = AtomicU32::new(2);
        let radio_slot = AtomicU32::new(0);
        ROUTE_SLOT.store(std::ptr::from_ref(&route_slot) as usize, Ordering::SeqCst);
        RADIO_SLOT.store(std::ptr::from_ref(&radio_slot) as usize, Ordering::SeqCst);
        ACTIVE.store(true, Ordering::SeqCst);
        SPEAKER.store(true, Ordering::SeqCst);
        RADIO.store(true, Ordering::SeqCst);
        set_playing(true);
        assert_eq!(speaker_route(0, 6, 0), 0);
        assert_eq!(route_slot.load(Ordering::SeqCst), 2);
        assert_eq!(radio_slot.load(Ordering::SeqCst), 0);

        let groups = vec![0u8; (FAKE_PAD_ID as usize + 1) * GROUP_SIZE];
        let groups = groups.as_ptr() as usize;
        FAKE_GROUPS.store(groups, Ordering::SeqCst);
        let full = fake_manager(4, 4, groups);
        unsafe { make_pad_group(full.as_ptr() as usize, fake_create, fake_register) };
        assert_eq!(FAKE_CREATED.load(Ordering::SeqCst), 0);
        assert_eq!(PAD_ROUTE.load(Ordering::SeqCst), u32::MAX);

        let manager = fake_manager(4, 64, groups);
        unsafe { make_pad_group(manager.as_ptr() as usize, fake_create, fake_register) };
        let group = groups + FAKE_PAD_ID as usize * GROUP_SIZE;
        assert_eq!(FAKE_CREATED.load(Ordering::SeqCst), 1);
        assert_eq!(FAKE_REGISTERED.load(Ordering::SeqCst), group);
        assert_eq!(PAD_ROUTE.load(Ordering::SeqCst), FAKE_PAD_ID);
        assert_eq!(PAD_GROUP.load(Ordering::SeqCst), group);
        assert_eq!(speaker_route(0, 6, 0), FAKE_PAD_ID as i32);
        assert_eq!(route_slot.load(Ordering::SeqCst), 6);
        assert_eq!(radio_slot.load(Ordering::SeqCst), 1);

        unsafe { make_pad_group(manager.as_ptr() as usize, fake_create, fake_register) };
        assert_eq!(FAKE_CREATED.load(Ordering::SeqCst), 1);

        let generation = RADIO_GEN.load(Ordering::SeqCst);
        set_playing(false);
        assert_eq!(speaker_route(0, 6, 0), 0);
        assert_eq!(route_slot.load(Ordering::SeqCst), 2);
        assert_eq!(radio_slot.load(Ordering::SeqCst), 0);
        assert_ne!(RADIO_GEN.load(Ordering::SeqCst), generation);
        assert_eq!(PAD_ROUTE.load(Ordering::SeqCst), FAKE_PAD_ID);

        // BT speaker live enables route 6 and police radio independently of USB PLAYING.
        assert!(!speaker_live_for(false));
        assert!(!speaker_live_for(true));
        set_bt_speaker_live(true);
        assert!(!speaker_live_for(false));
        assert!(speaker_live_for(true));
        assert!(speaker_live());
        assert_eq!(route_six(), 6);
        assert!(radio_on());
        assert_eq!(route_slot.load(Ordering::SeqCst), 6);
        assert_eq!(radio_slot.load(Ordering::SeqCst), 1);
        set_bt_speaker_live(false);
        assert!(!speaker_live_for(true));
        assert!(!speaker_live());
        assert_eq!(route_six(), 2);
        assert!(!radio_on());
        assert_eq!(route_slot.load(Ordering::SeqCst), 2);
        assert_eq!(radio_slot.load(Ordering::SeqCst), 0);

        // A DualShock 4 takes the sounds with the DualSense's speaker off, and only while it plays them.
        SPEAKER.store(false, Ordering::SeqCst);
        assert_eq!(route_slot.load(Ordering::SeqCst), 2);
        set_ds4_live(true);
        assert_eq!((route_six(), route_slot.load(Ordering::SeqCst), radio_slot.load(Ordering::SeqCst)), (6, 6, 1));
        assert_eq!(speaker_route(0, 6, 0), FAKE_PAD_ID as i32);
        assert!(!speaker_live_for(true) && !speaker_live_for(false), "a DualSense's speaker stays off");
        set_ds4_live(false);
        assert_eq!((route_six(), route_slot.load(Ordering::SeqCst), radio_slot.load(Ordering::SeqCst)), (2, 2, 0));
        assert_eq!(speaker_route(0, 6, 0), 0);
        SPEAKER.store(true, Ordering::SeqCst);

        set_playing(true);
        SPEAKER.store(false, Ordering::SeqCst);
        assert_eq!(speaker_route(0, 6, 0), 0);
        assert_eq!(route_six(), 2);
        SPEAKER.store(true, Ordering::SeqCst);
        RADIO.store(false, Ordering::SeqCst);
        assert_eq!(route_six(), 6);
        assert!(!radio_on());
        RADIO.store(true, Ordering::SeqCst);
        // The police radio alone: it goes to the pad, the phone and the menus stay.
        ONLY_RADIO.store(true, Ordering::SeqCst);
        refresh_route_six();
        assert!(radio_on() && speaker_live_for(false));
        assert_eq!((route_slot.load(Ordering::SeqCst), radio_slot.load(Ordering::SeqCst)), (2, 1));
        ONLY_RADIO.store(false, Ordering::SeqCst);
        ACTIVE.store(false, Ordering::SeqCst);
        assert_eq!(speaker_route(0, 6, 0), 0);
        assert_eq!(route_six(), 2);
        ROUTE_SLOT.store(0, Ordering::SeqCst);
        RADIO_SLOT.store(0, Ordering::SeqCst);
    }

        mod selector_six_runs {
        use super::super::selector_six;
        use std::sync::atomic::{AtomicU32, Ordering};

        #[repr(C)]
        #[derive(Default)]
        #[allow(dead_code)]
        struct Probe {
            stub: u64,
            sends: u64,
            gain: f32,
            pad0: u32,
            regs_in: [u64; 5],
            xmm_in: [u64; 2],
            regs_out: [u64; 5],
            xmm_out: [u64; 2],
            rsp_out: u64,
            rdi_out: u64,
            xmm6_out: u32,
            pad1: u32,
            send_group: u32,
            send_gain: f32,
            send_channel: u64,
            send_sends: u64,
            send_rsp: u64,
            send_calls: u64,
            rsp_in: u64,
        }

        const _: () = {
            assert!(std::mem::offset_of!(Probe, regs_in) == 0x18);
            assert!(std::mem::offset_of!(Probe, xmm_in) == 0x40);
            assert!(std::mem::offset_of!(Probe, regs_out) == 0x50);
            assert!(std::mem::offset_of!(Probe, xmm_out) == 0x78);
            assert!(std::mem::offset_of!(Probe, rsp_out) == 0x88);
            assert!(std::mem::offset_of!(Probe, xmm6_out) == 0x98);
            assert!(std::mem::offset_of!(Probe, send_group) == 0xa0);
            assert!(std::mem::offset_of!(Probe, send_calls) == 0xc0);
            assert!(std::mem::offset_of!(Probe, rsp_in) == 0xc8);
        };

        #[unsafe(naked)]
        unsafe extern "C" fn enter(_probe: *mut Probe) {
            core::arch::naked_asm!(
                "push rbx",
                "push rbp",
                "push rdi",
                "push rsi",
                "push r12",
                "push r13",
                "push r14",
                "push r15",
                "sub rsp, 0x18",
                "vmovups xmmword ptr [rsp], xmm6",
                "mov r12, rcx",
                "mov rdi, qword ptr [r12 + 0x08]",
                "vmovd xmm6, dword ptr [r12 + 0x10]",
                "vmovq xmm0, qword ptr [r12 + 0x40]",
                "vmovq xmm1, qword ptr [r12 + 0x48]",
                "mov rax, qword ptr [r12 + 0x18]",
                "mov rcx, qword ptr [r12 + 0x20]",
                "mov rdx, qword ptr [r12 + 0x28]",
                "mov r8, qword ptr [r12 + 0x30]",
                "mov r9, qword ptr [r12 + 0x38]",
                "mov qword ptr [r12 + 0xc8], rsp",
                "jmp qword ptr [r12]",
            )
        }

        #[unsafe(naked)]
        unsafe extern "C" fn fake_send() {
            core::arch::naked_asm!(
                "mov dword ptr [r12 + 0xa0], ecx",
                "vmovd dword ptr [r12 + 0xa4], xmm1",
                "mov qword ptr [r12 + 0xa8], r9",
                "mov qword ptr [r12 + 0xb0], r8",
                "mov qword ptr [r12 + 0xb8], rsp",
                "inc qword ptr [r12 + 0xc0]",
                "mov qword ptr [rsp + 0x08], -1",
                "mov qword ptr [rsp + 0x10], -1",
                "mov qword ptr [rsp + 0x18], -1",
                "mov qword ptr [rsp + 0x20], -1",
                "mov rax, -1",
                "mov rcx, -1",
                "mov rdx, -1",
                "mov r8, -1",
                "mov r9, -1",
                "vpcmpeqd xmm0, xmm0, xmm0",
                "vpcmpeqd xmm1, xmm1, xmm1",
                "ret",
            )
        }

        #[unsafe(naked)]
        unsafe extern "C" fn fake_case() {
            core::arch::naked_asm!(
                "mov qword ptr [r12 + 0x50], rax",
                "mov qword ptr [r12 + 0x58], rcx",
                "mov qword ptr [r12 + 0x60], rdx",
                "mov qword ptr [r12 + 0x68], r8",
                "mov qword ptr [r12 + 0x70], r9",
                "vmovq qword ptr [r12 + 0x78], xmm0",
                "vmovq qword ptr [r12 + 0x80], xmm1",
                "mov qword ptr [r12 + 0x88], rsp",
                "mov qword ptr [r12 + 0x90], rdi",
                "vmovd dword ptr [r12 + 0x98], xmm6",
                "vmovups xmm6, xmmword ptr [rsp]",
                "add rsp, 0x18",
                "pop r15",
                "pop r14",
                "pop r13",
                "pop r12",
                "pop rsi",
                "pop rdi",
                "pop rbp",
                "pop rbx",
                "ret",
            )
        }

        fn run(stub: usize, gain: f32) -> Probe {
            let mut probe = Probe {
                stub: stub as u64,
                sends: 0x5e4d_5e4d_0000_0010,
                gain,
                regs_in: [
                    0x1111_0000_0000_00aa,
                    0x2222_0000_0000_00cc,
                    0x3333_0000_0000_00dd,
                    0x4444_0000_0000_0088,
                    0x5555_0000_0000_0099,
                ],
                xmm_in: [0x3f80_0000_4000_0000, 0x4040_0000_4080_0000],
                ..Probe::default()
            };
            unsafe { enter(&mut probe) };
            probe
        }

        #[test]
        fn selector_six_sends_twice_the_gain_on_channel_zero_and_resumes_the_case() {
            use windows_sys::Win32::System::Memory::{
                MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
                VirtualFree,
            };
            let route = AtomicU32::new(u32::MAX);
            let code = selector_six(
                std::ptr::from_ref(&route) as usize,
                fake_send as unsafe extern "C" fn() as usize,
                fake_case as unsafe extern "C" fn() as usize,
            );
            let page = unsafe {
                VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE)
            };
            assert!(!page.is_null());
            unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast::<u8>(), code.len()) };
            for (group, gain) in [(u32::MAX, 0.75f32), (17, 0.3)] {
                route.store(group, Ordering::SeqCst);
                let p = run(page as usize, gain);
                assert_eq!(p.send_calls, 1);
                assert_eq!(p.send_group, group);
                assert_eq!(p.send_gain, gain + gain);
                assert_eq!(p.send_channel, 0);
                assert_eq!(p.send_sends, p.sends);
                assert_eq!(p.regs_out, p.regs_in);
                assert_eq!(p.xmm_out, p.xmm_in);
                assert_eq!(p.rdi_out, p.sends);
                assert_eq!(p.xmm6_out, gain.to_bits());
                assert_eq!(p.rsp_in % 16, 0);
                assert_eq!(p.rsp_out, p.rsp_in);
                assert_eq!((p.send_rsp + 8) % 16, 0);
                assert_eq!(p.send_rsp + 8, p.rsp_in - 5 * 8 - 0x48);
            }
            unsafe { VirtualFree(page, 0, MEM_RELEASE) };
        }
    }

    #[test]
    fn the_police_radio_alone_is_a_choice_of_its_own() {
        for on in [Some("police"), Some(" Police ")] {
            assert!(only_police_radio(on) && !speaker_enabled(on), "{on:?}");
        }
        for not in [None, Some(""), Some("0"), Some("1"), Some("on")] {
            assert!(!only_police_radio(not), "{not:?}");
        }
    }

    /// Runs what is put in the place of the title's two comparisons.
    #[test]
    fn the_radio_s_own_way_leads_to_the_pad_and_every_other_where_it_led() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
        };
        const RETURNS: [u8; 6] = [0xb8, 0, 0, 0, 0, 0xc3];
        let page = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        assert_ne!(page, 0);
        let put = |at: usize, code: &[u8]| unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), (page + at) as *mut u8, code.len()) };
        let (flag, selector, on, case) = (page + 0x800, page + 0x900, page + 0x910, page + 0x920);
        for (at, says) in [(0x900, 1), (0x910, 2), (0x920, 3)] {
            let mut code = RETURNS;
            code[1] = says;
            put(at, &code);
        }
        put(0, &route_chooser(page, flag, selector, on, case).unwrap());
        // Both save rbp, which the title's code has its way or its frame in: `push rbp; mov rbp, rcx; call; pop rbp; ret`.
        let enter = |at: usize, to: i32| {
            let mut code = [0x55, 0x48, 0x89, 0xcd, 0xe8, 0, 0, 0, 0, 0x5d, 0xc3];
            code[5..9].copy_from_slice(&(to - (at as i32 + 9)).to_le_bytes());
            put(at, &code);
            unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> u32>(page + at) }
        };
        let way = enter(0x100, 0);
        let radio = usize::from(RADIO_ALONE);
        for (playing, route, expected) in
            [(1, 6, 3), (1, radio, 1), (0, radio, 2), (0, 6, 3), (1, 2, 2), (1, 7, 2), (1, 0x77, 2), (1, usize::MAX, 2)]
        {
            unsafe { (*(flag as *const AtomicU32)).store(playing, Ordering::SeqCst) };
            assert_eq!(way(route), expected, "way {route:#x}, the pad plays: {playing}");
        }
        assert!(route_chooser(page, flag + 0x1_0000_0000, selector, on, case).is_none());

        // `sete al; movzx eax, al; ret` where the title goes on.
        put(0x930, &[0x0f, 0x94, 0xc0, 0x0f, 0xb6, 0xc0, 0xc3]);
        put(0x40, &dry_chooser(page + 0x930));
        let dry = enter(0x120, 0x40);
        let mut frame = [0u8; 0x900];
        for (route, expected) in [(6, 1), (RADIO_ALONE, 1), (2, 0), (7, 0), (0, 0)] {
            frame[0x8fe] = route;
            assert_eq!(dry(frame.as_ptr() as usize), expected, "way {route:#x}");
        }
        unsafe { VirtualFree(page as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn pad_speaker_is_opt_in() {
        for off in [None, Some(""), Some("0"), Some("off"), Some("auto")] {
            assert!(!speaker_enabled(off), "{off:?}");
        }
        for on in [Some("1"), Some("on"), Some("true"), Some("yes")] {
            assert!(speaker_enabled(on), "{on:?}");
        }
    }

    #[test]
    fn phone_voices_stay_on_the_main_output_unless_asked_for() {
        for not_asked in [None, Some(""), Some("0"), Some("off"), Some("auto")] {
            assert!(!routes_phone_voices(not_asked, true, false), "{not_asked:?}");
        }
        assert!(routes_phone_voices(Some("1"), true, false));
        // Neither with the speaker off nor with the police radio alone on it.
        assert!(!routes_phone_voices(Some("1"), false, false));
        assert!(!routes_phone_voices(Some("1"), true, true));
    }

    #[test]
    fn speaker_off_skips_pad_speaker_hook_and_mutes_radio_and_supports_plus_12db() {
        assert!(!should_hook_pad_speaker(false, false));
        assert!(should_hook_pad_speaker(true, false));
        assert!(should_hook_pad_speaker(false, true));
        // +12 dB speaker gain (#141): 10^(12/20) ~= 3.98107
        let gain_12 = speaker_gain_from_text(Some("12"));
        assert!((gain_12 - 10f32.powf(12.0 / 20.0)).abs() < 1e-4, "got {gain_12}");
        let gain_plus12 = speaker_gain_from_text(Some("+12.0"));
        assert!((gain_plus12 - gain_12).abs() < 1e-4);
        // When SPEAKER is off, interleave writes silence to channels 1 & 2 even if buffer has samples.
        let mut out = [99.0f32; 8];
        interleave(&[[0.25, -0.25], [0.5, -0.5]], &[[0.8, 0.8], [-0.8, -0.8]], 1.0, 0.0, 4, &mut out);
        assert_eq!(out[0], 0.0);
        assert_eq!(out[1], 0.0);
        assert_eq!(out[4], 0.0);
        assert_eq!(out[5], 0.0);
        assert_eq!(out[2], 0.25);
        assert_eq!(out[3], -0.25);
    }

    #[test]
    fn speaker_resampler_preserves_pitch_and_boundary_continuity() {
        const FREQ: f32 = 440.0;
        let mut resampler = SpeakerResampler::default();
        let mut input = [0.0f32; BT_BLOCK];
        let mut output = [0.0f32; BT_SPEAKER_FRAMES];
        let mut all = Vec::with_capacity(10 * BT_SPEAKER_FRAMES);
        let mut sample_idx = 0usize;
        for _ in 0..10 {
            for s in &mut input {
                *s = 0.5 * (std::f32::consts::TAU * FREQ * sample_idx as f32 / RATE as f32).sin();
                sample_idx += 1;
            }
            resampler.process(&input, &mut output);
            all.extend_from_slice(&output);
        }
        // Skip first block while Catmull-Rom history warms up from zero.
        let mut max_err = 0.0f32;
        for (n, &got) in all.iter().enumerate().skip(BT_SPEAKER_FRAMES) {
            let src_pos = n as f32 * (16.0 / 15.0) - 1.0;
            let expected = 0.5 * (std::f32::consts::TAU * FREQ * src_pos / RATE as f32).sin();
            max_err = max_err.max((got - expected).abs());
        }
        assert!(max_err < 0.002, "max_err={max_err}");
    }

    #[test]
    fn a_dualshock_4_that_takes_no_audio_is_left_alone_until_it_comes_back() {
        let mut tries = super::player::Ds4Tries::default();
        assert!(!tries.count(7, false) && !tries.count(7, false));
        assert_eq!(tries.given_up(), None);
        assert!(!tries.count(7, true), "one that played starts over");
        assert!(!tries.count(7, false) && !tries.count(7, false) && tries.count(7, false));
        assert_eq!(tries.given_up(), Some(7));
        // The same pad connected again has another number.
        assert!(!tries.count(8, false));
        assert_eq!(tries.given_up(), None);
    }

    #[test]
    fn audio_transport_selection_prevents_usb_bt_split_brain() {
        use super::player::{AudioTransport, select_audio_transport};
        // BT pad active + USB charging cable exposing a 4-ch endpoint -> stay on BT.
        assert_eq!(select_audio_transport(Some(true), true, true), AudioTransport::Bluetooth);
        assert_eq!(select_audio_transport(Some(true), true, false), AudioTransport::None);
        // Wired USB pad active -> use USB (never steal another BT pad while wired).
        assert_eq!(select_audio_transport(Some(false), true, true), AudioTransport::Usb);
        assert_eq!(select_audio_transport(Some(false), false, true), AudioTransport::None);
        // SDL/no native HID DualSense -> prefer USB endpoint, else BT.
        assert_eq!(select_audio_transport(None, true, true), AudioTransport::Usb);
        assert_eq!(select_audio_transport(None, false, true), AudioTransport::Bluetooth);
        assert_eq!(select_audio_transport(None, false, false), AudioTransport::None);
    }
}
