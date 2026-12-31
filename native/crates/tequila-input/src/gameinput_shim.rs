//! Minimal, panic-safe COM `GameInputCreate` shim for Native mode.
//!
//! Backs `gameinput.dll` ordinal `#1` with `tequila-input`'s live raw host
//! gamepad state (without `mnk` mapping) and raw keyboard state so external
//! mods such as `jf-pc-native-controls` can obtain a working `IGameInput`
//! interface and chain or replace the IAT slot at `GAME_INPUT_SLOT`.
//!
//! Vtable layouts match `crates/larp-hle/src/modules/gameinput.rs`:
//! - `IGameInput`: `GetCurrentTimestamp` (+0x18), `GetCurrentReading` (+0x20).
//! - `IGameInputDevice`: `GetDeviceInfo` (+0x18), `GetDeviceStatus` (+0x20),
//!   `SetRumbleState` (+0x50).
//! - `IGameInputReading`: `GetInputKind` (+0x18), `GetSequenceNumber` (+0x20),
//!   `GetTimestamp` (+0x28), `GetDevice` (+0x30), `GetKeyCount` (+0x70),
//!   `GetKeyState` (+0x78), `GetGamepadState` (+0xb0).

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Instant;

use crate::keys::Keys;
use crate::pad::{OURS, PadState};
use crate::{rumble, vibration};

pub(crate) type HRESULT = i32;
pub(crate) const S_OK: HRESULT = 0;
pub(crate) const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
pub(crate) const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as i32;
pub(crate) const E_INVALIDARG: HRESULT = 0x8007_0057_u32 as i32;
pub(crate) const READING_NOT_FOUND: HRESULT = 0x838A_0003_u32 as i32;
pub(crate) const DEVICE_NOT_FOUND: HRESULT = 0x838A_0002_u32 as i32;

pub(crate) const KEYBOARD_KIND: u32 = 0x10;
pub(crate) const GAMEPAD_KIND: u32 = 0x4_0000;
const STATUS_CONNECTED: u32 = 0x3;

const PAD: usize = 0;
const KEYBOARD: usize = 1;
const DEVICES: usize = 2;

/// Exact ABI layout of `GameInputGamepadState` (28 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct GameInputGamepadState {
    pub buttons: u32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}

/// Exact ABI layout of `GameInputKeyState` (12 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct GameInputKeyState {
    pub scan_code: u32,
    pub code_point: u32,
    pub virtual_key: u8,
    pub dead_key: bool,
}

const _: () = assert!(size_of::<GameInputGamepadState>() == 28 && size_of::<GameInputKeyState>() == 12);

#[repr(C)]
struct Table<const N: usize>([*const (); N]);
// SAFETY: function pointers only.
unsafe impl<const N: usize> Sync for Table<N> {}

#[repr(C)]
pub struct Object {
    vtable: &'static Table<22>,
}

#[repr(C)]
#[derive(Default)]
struct DeviceInfo {
    size: u32,
    vendor: u16,
    product: u16,
    revision: u16,
    interface: u8,
    collection: u8,
    usage: [u16; 2],
    versions: [u16; 8],
    id: [u8; 32],
    root_id: [u8; 32],
    family: i32,
    capabilities: u32,
    supported_input: u32,
    rumble_motors: u32,
    rest: [u64; 26],
}

const _: () = assert!(std::mem::offset_of!(DeviceInfo, id) == 0x20);

#[repr(C)]
pub struct Device {
    vtable: &'static Table<21>,
    index: usize,
    info: DeviceInfo,
}

impl Device {
    fn new(index: usize) -> Self {
        let mut id = [0u8; 32];
        id[..4].copy_from_slice(b"larp");
        id[31] = index as u8 + 1;
        let info = DeviceInfo {
            size: size_of::<DeviceInfo>() as u32,
            id,
            root_id: id,
            supported_input: device_kind(index),
            rumble_motors: if index == PAD { 0x3 } else { 0 },
            ..Default::default()
        };
        Self { vtable: &DEVICE_VTABLE, index, info }
    }
}

fn device_kind(index: usize) -> u32 {
    if index == KEYBOARD { KEYBOARD_KIND } else { GAMEPAD_KIND }
}

enum ReadingValue {
    Pad(GameInputGamepadState),
    Keys(Keys),
}

#[repr(C)]
pub struct Reading {
    vtable: &'static Table<25>,
    refs: AtomicU32,
    device: *const Device,
    sequence: u64,
    timestamp: u64,
    value: ReadingValue,
}

impl Reading {
    fn kind(&self) -> u32 {
        match self.value {
            ReadingValue::Pad(_) => GAMEPAD_KIND,
            ReadingValue::Keys(_) => KEYBOARD_KIND,
        }
    }
}

struct ShimState {
    pad: GameInputGamepadState,
    pad_seq: u64,
    pad_ts: u64,
    keys: Keys,
    keys_seq: u64,
    keys_ts: u64,
}

struct Shim {
    object: Object,
    devices: [Device; DEVICES],
    state: Mutex<ShimState>,
}

static SHIM_ACTIVE: AtomicBool = AtomicBool::new(false);
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn now_us() -> u64 {
    START.elapsed().as_micros() as u64
}

/// When somebody last read the pad from this shim ([`now_us`] and one; 0: never).
static PAD_READ_AT: AtomicU64 = AtomicU64::new(0);
/// A mod that polls on a thread of its own reads it at least this often (microseconds).
const PAD_READ_RECENTLY: u64 = 250_000;

/// Whether an external hook reads our pad. What it answers is then made of the
/// player's controller, and what is missing from it the mod took on purpose.
pub(crate) fn pad_is_chained() -> bool {
    chained(PAD_READ_AT.load(Relaxed), now_us())
}

fn chained(read_at: u64, now: u64) -> bool {
    read_at != 0 && (now + 1).saturating_sub(read_at) <= PAD_READ_RECENTLY
}

static SHIM: LazyLock<Shim> = LazyLock::new(|| {
    let ts = now_us();
    Shim {
        object: Object { vtable: &INPUT_VTABLE },
        devices: [Device::new(PAD), Device::new(KEYBOARD)],
        state: Mutex::new(ShimState {
            pad: GameInputGamepadState::default(),
            pad_seq: 1,
            pad_ts: ts,
            keys: Keys::default(),
            keys_seq: 1,
            keys_ts: ts,
        }),
    }
});

fn lock_state() -> std::sync::MutexGuard<'static, ShimState> {
    SHIM.state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn extended_scan_code(vk: u8, raw_scan: u32) -> u32 {
    let extended = matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B..=0x5D | 0x6F | 0xA3 | 0xA5);
    if extended { raw_scan | 0xE000 } else { raw_scan }
}

fn key_state_of(vk: u8) -> GameInputKeyState {
    #[cfg(windows)]
    let raw_scan = {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC_EX, MapVirtualKeyW};
        // SAFETY: plain query.
        unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) }
    };
    #[cfg(not(windows))]
    let raw_scan = 0u32;
    GameInputKeyState {
        scan_code: extended_scan_code(vk, raw_scan),
        code_point: 0,
        virtual_key: vk,
        dead_key: false,
    }
}

fn pad_to_gameinput(pad: PadState) -> GameInputGamepadState {
    GameInputGamepadState {
        buttons: pad.buttons & !OURS,
        left_trigger: pad.left_trigger,
        right_trigger: pad.right_trigger,
        left_x: pad.left_x,
        left_y: pad.left_y,
        right_x: pad.right_x,
        right_y: pad.right_y,
    }
}

pub(crate) fn gameinput_to_pad(state: &GameInputGamepadState) -> PadState {
    PadState {
        buttons: state.buttons & !OURS,
        left_trigger: state.left_trigger,
        right_trigger: state.right_trigger,
        left_x: state.left_x,
        left_y: state.left_y,
        right_x: state.right_x,
        right_y: state.right_y,
    }
}

/// Publishes the latest raw host gamepad state (without `mnk` mapping) and raw
/// keyboard state for the COM `GameInputCreate` shim.
pub(crate) fn publish(pad: PadState, keys: Keys) {
    if !SHIM_ACTIVE.load(Relaxed) && !external_gameinput_hooked() {
        return;
    }
    let gi_pad = pad_to_gameinput(pad);
    let mut state = lock_state();
    if state.pad == gi_pad && state.keys == keys {
        return;
    }
    let ts = now_us();
    if state.pad != gi_pad {
        state.pad = gi_pad;
        state.pad_seq += 1;
        state.pad_ts = ts;
    }
    if state.keys != keys {
        state.keys = keys;
        state.keys_seq += 1;
        state.keys_ts = ts;
    }
}

/// Returns whether a slot pointer represents an external mod's
/// `GameInputCreate` hook rather than this shim (or empty).
pub(crate) fn is_external_hook_fn(slot_fn: usize) -> bool {
    slot_fn != 0 && slot_fn != game_input_create as *const () as usize
}

/// Returns `true` if the title's GameInput import was replaced with something
/// other than [`game_input_create`] (for example by `jf-pc-native-controls`).
pub fn external_gameinput_hooked() -> bool {
    crate::engine::game_input_slot_fn().is_some_and(is_external_hook_fn)
}

/// Whether a mod replaced methods in this shim's own tables instead of the title's import: the factory stays ours, but what is read
/// through the interfaces goes through the mod.
pub(crate) fn shim_wrapped() -> bool {
    replaced(&INPUT_VTABLE, 0x20, current_reading as *const ())
        || replaced(&READING_VTABLE, 0x70, reading_key_count as *const ())
        || replaced(&READING_VTABLE, 0x78, reading_key_state as *const ())
        || replaced(&READING_VTABLE, 0xb0, reading_gamepad_state as *const ())
}

fn replaced<const N: usize>(table: &'static Table<N>, offset: usize, ours: *const ()) -> bool {
    // SAFETY: an aligned entry of a static table. Volatile, because a mod writes to it behind the compiler's back (after making its page
    // writable), so the value the table was built with must not be assumed.
    unsafe { std::ptr::read_volatile(&raw const table.0[offset / size_of::<usize>()]) != ours }
}

/// Ordinal `#1` export for `gameinput.dll` in Native mode.
///
/// # Safety
/// A non-null `out` must be writable for one interface pointer.
pub(crate) unsafe extern "system" fn game_input_create(out: *mut *const Object) -> HRESULT {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return E_INVALIDARG;
        }
        SHIM_ACTIVE.store(true, Relaxed);
        // SAFETY: checked non-null; caller provides space for a pointer.
        unsafe { out.write(&SHIM.object) };
        S_OK
    }))
    .unwrap_or(E_NOTIMPL)
}

fn fail(out: *mut *const c_void, hr: HRESULT) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(std::ptr::null()) };
    }
    hr
}

extern "system" fn no_interface(_: *const c_void, _iid: *const c_void, out: *mut *const c_void) -> HRESULT {
    fail(out, E_NOINTERFACE)
}

extern "system" fn add_ref(_: *const c_void) -> u32 {
    1
}

extern "system" fn current_timestamp(_: *const Object) -> u64 {
    now_us()
}

fn device_index(device: *const Device) -> Option<usize> {
    if device.is_null() {
        return None;
    }
    SHIM.devices.iter().position(|d| std::ptr::eq(d, device))
}

fn alloc_reading(index: usize, sequence: u64, timestamp: u64, value: ReadingValue) -> *const c_void {
    let reading = Box::new(Reading {
        vtable: &READING_VTABLE,
        refs: AtomicU32::new(1),
        device: &SHIM.devices[index],
        sequence,
        timestamp,
        value,
    });
    Box::into_raw(reading).cast()
}

extern "system" fn current_reading(
    _this: *const Object,
    kind: u32,
    device: *const Device,
    out: *mut *const c_void,
) -> HRESULT {
    catch_unwind(AssertUnwindSafe(|| {
        if out.is_null() {
            return E_INVALIDARG;
        }
        let state = lock_state();
        let pick_pad = || {
            (kind & GAMEPAD_KIND != 0).then(|| (PAD, state.pad_seq, state.pad_ts, ReadingValue::Pad(state.pad)))
        };
        let pick_keys = || {
            (kind & KEYBOARD_KIND != 0)
                .then_some((KEYBOARD, state.keys_seq, state.keys_ts, ReadingValue::Keys(state.keys)))
        };
        let chosen = if device.is_null() {
            match (pick_pad(), pick_keys()) {
                (Some(p), Some(k)) => Some(if k.2 > p.2 { k } else { p }),
                (Some(p), None) => Some(p),
                (None, Some(k)) => Some(k),
                (None, None) => None,
            }
        } else {
            match device_index(device) {
                None => return fail(out, E_INVALIDARG),
                Some(PAD) => pick_pad(),
                Some(KEYBOARD) => pick_keys(),
                Some(_) => None,
            }
        };
        drop(state);
        match chosen {
            Some((index, seq, ts, value)) => {
                // SAFETY: checked non-null.
                unsafe { out.write(alloc_reading(index, seq, ts, value)) };
                S_OK
            }
            None => fail(out, READING_NOT_FOUND),
        }
    }))
    .unwrap_or_else(|_| fail(out, E_NOTIMPL))
}

extern "system" fn not_impl_reading(
    _this: *const Object,
    _ref_reading: *const Reading,
    _kind: u32,
    _device: *const Device,
    out: *mut *const c_void,
) -> HRESULT {
    fail(out, READING_NOT_FOUND)
}

extern "system" fn not_impl_temporal(
    _this: *const Object,
    _time: u64,
    _device: *const Device,
    out: *mut *const c_void,
) -> HRESULT {
    fail(out, READING_NOT_FOUND)
}

extern "system" fn register_noop_reading(
    _this: *const Object,
    _device: *const c_void,
    _kind: u32,
    _threshold: f32,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(1) };
    }
    S_OK
}

extern "system" fn register_noop_device(
    _this: *const Object,
    _device: *const Device,
    _kind: u32,
    _status: u32,
    _enumeration: u32,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(1) };
    }
    S_OK
}

extern "system" fn register_noop_other(
    _this: *const Object,
    _device: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    if !out.is_null() {
        // SAFETY: checked non-null.
        unsafe { out.write(1) };
    }
    S_OK
}

extern "system" fn stop_callback(_this: *const Object, _token: u64) {}

extern "system" fn unregister_callback(_this: *const Object, _token: u64, _timeout: u64) -> bool {
    true
}

extern "system" fn create_dispatcher(_this: *const Object, out: *mut *const c_void) -> HRESULT {
    fail(out, E_NOTIMPL)
}

extern "system" fn create_aggregate(_this: *const Object, _kind: u32, out: *mut *const c_void) -> HRESULT {
    fail(out, E_NOTIMPL)
}

extern "system" fn find_by_id(_this: *const Object, id: *const [u8; 32], out: *mut *const c_void) -> HRESULT {
    if id.is_null() || out.is_null() {
        return fail(out, E_INVALIDARG);
    }
    // SAFETY: checked non-null.
    let id = unsafe { &*id };
    match SHIM.devices.iter().find(|d| d.info.id == *id) {
        Some(device) => {
            // SAFETY: checked non-null.
            unsafe { out.write((device as *const Device).cast()) };
            S_OK
        }
        None => fail(out, DEVICE_NOT_FOUND),
    }
}

extern "system" fn find_device_none(_this: *const Object, _value: *const c_void, out: *mut *const c_void) -> HRESULT {
    fail(out, DEVICE_NOT_FOUND)
}

extern "system" fn enable_oem_device(
    _this: *const Object,
    _vendor: u16,
    _product: u16,
    _interface: u8,
    _collection: u8,
) -> HRESULT {
    S_OK
}

extern "system" fn set_focus_policy(_this: *const Object, _policy: u32) {}

static INPUT_VTABLE: Table<22> = Table([
    no_interface as *const (),          // 0x00 QueryInterface
    add_ref as *const (),               // 0x08 AddRef
    add_ref as *const (),               // 0x10 Release
    current_timestamp as *const (),     // 0x18 GetCurrentTimestamp
    current_reading as *const (),       // 0x20 GetCurrentReading
    not_impl_reading as *const (),      // 0x28 GetNextReading
    not_impl_reading as *const (),      // 0x30 GetPreviousReading
    not_impl_temporal as *const (),     // 0x38 GetTemporalReading
    register_noop_reading as *const (), // 0x40 RegisterReadingCallback
    register_noop_device as *const (),  // 0x48 RegisterDeviceCallback
    register_noop_other as *const (),   // 0x50 RegisterGuideButtonCallback
    register_noop_other as *const (),   // 0x58 RegisterKeyboardLayoutCallback
    stop_callback as *const (),         // 0x60 StopCallback
    unregister_callback as *const (),   // 0x68 UnregisterCallback
    create_dispatcher as *const (),     // 0x70 CreateDispatcher
    create_aggregate as *const (),      // 0x78 CreateAggregateDevice
    find_by_id as *const (),            // 0x80 FindDeviceFromId
    find_device_none as *const (),      // 0x88 FindDeviceFromObject
    find_device_none as *const (),      // 0x90 FindDeviceFromPlatformHandle
    find_device_none as *const (),      // 0x98 FindDeviceFromPlatformString
    enable_oem_device as *const (),     // 0xa0 EnableOemDeviceSupport
    set_focus_policy as *const (),      // 0xa8 SetFocusPolicy
]);

extern "system" fn device_info(this: *const Device) -> *const DeviceInfo {
    if this.is_null() {
        return std::ptr::null();
    }
    // SAFETY: one of our static `SHIM.devices`.
    unsafe { &(*this).info }
}

extern "system" fn device_status(_this: *const Device) -> u32 {
    STATUS_CONNECTED
}

extern "system" fn set_rumble(this: *const Device, params: *const [f32; 4]) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if this.is_null() {
            return;
        }
        // SAFETY: one of our static `SHIM.devices`.
        let device = unsafe { &*this };
        if device.index != PAD {
            return;
        }
        let levels = if params.is_null() {
            [0.0; 4]
        } else {
            // SAFETY: checked non-null.
            unsafe { *params }
        };
        let [low, high, ..] = vibration::game_levels(levels);
        rumble::set(low, high);
    }));
}

extern "system" fn device_unsupported(_: *const c_void) -> HRESULT {
    E_NOTIMPL
}

static DEVICE_VTABLE: Table<21> = Table([
    no_interface as *const (),       // 0x00 QueryInterface
    add_ref as *const (),            // 0x08 AddRef
    add_ref as *const (),            // 0x10 Release
    device_info as *const (),        // 0x18 GetDeviceInfo
    device_status as *const (),      // 0x20 GetDeviceStatus
    device_unsupported as *const (), // 0x28 battery
    device_unsupported as *const (), // 0x30 force feedback
    device_unsupported as *const (), // 0x38
    device_unsupported as *const (), // 0x40
    device_unsupported as *const (), // 0x48 haptics
    set_rumble as *const (),         // 0x50 SetRumbleState
    device_unsupported as *const (), // 0x58
    device_unsupported as *const (), // 0x60
    device_unsupported as *const (), // 0x68
    device_unsupported as *const (), // 0x70
    device_unsupported as *const (), // 0x78
    device_unsupported as *const (), // 0x80
    device_unsupported as *const (), // 0x88
    device_unsupported as *const (), // 0x90
    device_unsupported as *const (), // 0x98
    device_unsupported as *const (), // 0xa0
]);

fn reading_ref<'a>(this: *const Reading) -> Option<&'a Reading> {
    // SAFETY: valid reading returned by `current_reading`.
    unsafe { this.as_ref() }
}

extern "system" fn reading_add_ref(this: *const Reading) -> u32 {
    reading_ref(this).map_or(0, |r| r.refs.fetch_add(1, Ordering::Relaxed) + 1)
}

extern "system" fn reading_release(this: *const Reading) -> u32 {
    let Some(r) = reading_ref(this) else { return 0 };
    let left = r.refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        // SAFETY: last ref dropped; created by `Box::into_raw`.
        drop(unsafe { Box::from_raw(this.cast_mut()) });
    }
    left
}

extern "system" fn reading_input_kind(this: *const Reading) -> u32 {
    reading_ref(this).map_or(0, Reading::kind)
}

extern "system" fn reading_sequence_number(this: *const Reading, kind: u32) -> u64 {
    reading_ref(this).map_or(0, |r| if r.kind() & kind != 0 { r.sequence } else { 0 })
}

extern "system" fn reading_timestamp(this: *const Reading) -> u64 {
    reading_ref(this).map_or(0, |r| r.timestamp)
}

extern "system" fn reading_device(this: *const Reading, out: *mut *const Device) {
    if out.is_null() {
        return;
    }
    let dev = reading_ref(this).map_or(std::ptr::null(), |r| r.device);
    // SAFETY: checked non-null.
    unsafe { out.write(dev) };
}

extern "system" fn reading_key_count(this: *const Reading) -> u32 {
    match reading_ref(this).map(|r| &r.value) {
        Some(ReadingValue::Keys(keys)) => keys.iter().count() as u32,
        _ => 0,
    }
}

extern "system" fn reading_key_state(this: *const Reading, count: u32, out: *mut GameInputKeyState) -> u32 {
    if out.is_null() {
        return 0;
    }
    match reading_ref(this).map(|r| &r.value) {
        Some(ReadingValue::Keys(keys)) => {
            // Translate only the keys a client asks for, outside the state lock.
            let mut written = 0;
            for vk in keys.iter().take(count as usize) {
                // SAFETY: caller supplies room for `count` items.
                unsafe { out.add(written).write(key_state_of(vk)) };
                written += 1;
            }
            written as u32
        }
        _ => 0,
    }
}

extern "system" fn reading_gamepad_state(this: *const Reading, out: *mut GameInputGamepadState) -> bool {
    if out.is_null() {
        return false;
    }
    match reading_ref(this).map(|r| &r.value) {
        Some(ReadingValue::Pad(state)) => {
            PAD_READ_AT.store(now_us() + 1, Relaxed);
            // SAFETY: checked non-null.
            unsafe { out.write(*state) };
            true
        }
        _ => false,
    }
}

extern "system" fn reading_nothing(_: *const c_void) -> usize {
    0
}

static READING_VTABLE: Table<25> = Table([
    no_interface as *const (),            // 0x00 QueryInterface
    reading_add_ref as *const (),         // 0x08 AddRef
    reading_release as *const (),         // 0x10 Release
    reading_input_kind as *const (),      // 0x18 GetInputKind
    reading_sequence_number as *const (), // 0x20 GetSequenceNumber
    reading_timestamp as *const (),       // 0x28 GetTimestamp
    reading_device as *const (),          // 0x30 GetDevice
    reading_nothing as *const (),         // 0x38 raw report
    reading_nothing as *const (),         // 0x40 controller axes
    reading_nothing as *const (),         // 0x48
    reading_nothing as *const (),         // 0x50 controller buttons
    reading_nothing as *const (),         // 0x58
    reading_nothing as *const (),         // 0x60 controller switches
    reading_nothing as *const (),         // 0x68
    reading_key_count as *const (),       // 0x70 GetKeyCount
    reading_key_state as *const (),       // 0x78 GetKeyState
    reading_nothing as *const (),         // 0x80 mouse
    reading_nothing as *const (),         // 0x88 touch
    reading_nothing as *const (),         // 0x90
    reading_nothing as *const (),         // 0x98 motion
    reading_nothing as *const (),         // 0xa0 arcade stick
    reading_nothing as *const (),         // 0xa8 flight stick
    reading_gamepad_state as *const (),   // 0xb0 GetGamepadState
    reading_nothing as *const (),         // 0xb8 racing wheel
    reading_nothing as *const (),         // 0xc0 UI navigation
]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::A;

    #[test]
    fn vtable_offsets_match_gameinput_abi() {
        assert_eq!(INPUT_VTABLE.0[0x18 / 8], current_timestamp as *const ());
        assert_eq!(INPUT_VTABLE.0[0x20 / 8], current_reading as *const ());
        assert_eq!(DEVICE_VTABLE.0[0x18 / 8], device_info as *const ());
        assert_eq!(DEVICE_VTABLE.0[0x20 / 8], device_status as *const ());
        assert_eq!(DEVICE_VTABLE.0[0x50 / 8], set_rumble as *const ());
        assert_eq!(READING_VTABLE.0[0x18 / 8], reading_input_kind as *const ());
        assert_eq!(READING_VTABLE.0[0x20 / 8], reading_sequence_number as *const ());
        assert_eq!(READING_VTABLE.0[0x28 / 8], reading_timestamp as *const ());
        assert_eq!(READING_VTABLE.0[0x30 / 8], reading_device as *const ());
        assert_eq!(READING_VTABLE.0[0x70 / 8], reading_key_count as *const ());
        assert_eq!(READING_VTABLE.0[0x78 / 8], reading_key_state as *const ());
        assert_eq!(READING_VTABLE.0[0xb0 / 8], reading_gamepad_state as *const ());
    }

    #[test]
    fn create_and_read_gamepad_and_keyboard_states() {
        let mut obj: *const Object = std::ptr::null();
        assert_eq!(unsafe { game_input_create(std::ptr::null_mut()) }, E_INVALIDARG);
        assert_eq!(unsafe { game_input_create(&mut obj) }, S_OK);
        assert!(!obj.is_null());

        let pad = PadState { buttons: A | OURS, left_trigger: 0.25, right_trigger: 0.75, left_x: -0.5, left_y: 0.5, right_x: 0.2, right_y: -0.4 };
        let keys: Keys = [b'W', 0x26].into_iter().collect();
        publish(pad, keys);

        // Read gamepad via vtable slot +0x20.
        type GetCurrent = unsafe extern "system" fn(*const Object, u32, *const Device, *mut *const c_void) -> HRESULT;
        let get_current: GetCurrent = unsafe { std::mem::transmute((*(*obj).vtable).0[0x20 / 8]) };

        let mut pad_reading: *const c_void = std::ptr::null();
        assert_eq!(unsafe { get_current(obj, GAMEPAD_KIND, std::ptr::null(), &mut pad_reading) }, S_OK);
        let pad_reading = pad_reading as *const Reading;
        assert_eq!(reading_input_kind(pad_reading), GAMEPAD_KIND);
        assert!(reading_sequence_number(pad_reading, GAMEPAD_KIND) >= 2);
        assert_eq!(reading_sequence_number(pad_reading, KEYBOARD_KIND), 0);
        let mut dev: *const Device = std::ptr::null();
        reading_device(pad_reading, &mut dev);
        assert!(!dev.is_null());
        assert_eq!(device_status(dev), STATUS_CONNECTED);
        let info = unsafe { &*device_info(dev) };
        assert_eq!(&info.id[..4], b"larp");
        let mut got_pad = GameInputGamepadState::default();
        assert!(reading_gamepad_state(pad_reading, &mut got_pad));
        assert_eq!(got_pad, pad_to_gameinput(pad));
        assert_eq!(got_pad.buttons, A);
        assert_eq!(reading_add_ref(pad_reading), 2);
        assert_eq!(reading_release(pad_reading), 1);
        assert_eq!(reading_release(pad_reading), 0);

        // Read keyboard.
        let mut kb_reading: *const c_void = std::ptr::null();
        assert_eq!(unsafe { get_current(obj, KEYBOARD_KIND, std::ptr::null(), &mut kb_reading) }, S_OK);
        let kb_reading = kb_reading as *const Reading;
        assert_eq!(reading_input_kind(kb_reading), KEYBOARD_KIND);
        assert_eq!(reading_key_count(kb_reading), 2);
        let mut got_keys = [GameInputKeyState::default(); 4];
        assert_eq!(reading_key_state(kb_reading, 4, got_keys.as_mut_ptr()), 2);
        assert_eq!(got_keys[0].virtual_key, 0x26);
        assert_ne!(got_keys[0].scan_code & 0xE000, 0);
        assert_eq!(got_keys[1].virtual_key, b'W');
        assert_eq!(reading_release(kb_reading), 0);

        // Combined mask returns a valid reading of either kind.
        let mut any_reading: *const c_void = std::ptr::null();
        assert_eq!(unsafe { get_current(obj, GAMEPAD_KIND | KEYBOARD_KIND, std::ptr::null(), &mut any_reading) }, S_OK);
        let any_reading = any_reading as *const Reading;
        assert!(reading_input_kind(any_reading) & (GAMEPAD_KIND | KEYBOARD_KIND) != 0);
        assert_eq!(reading_release(any_reading), 0);

        // Unknown kind returns READING_NOT_FOUND.
        let mut none: *const c_void = std::ptr::null();
        assert_eq!(unsafe { get_current(obj, 0, std::ptr::null(), &mut none) }, READING_NOT_FOUND);
        assert!(none.is_null());
    }

    #[test]
    fn an_early_hook_can_chain_the_first_frame_and_does_not_get_rebound() {
        use std::sync::atomic::AtomicUsize;

        const THIS: &str = concat!(module_path!(), "::an_early_hook_can_chain_the_first_frame_and_does_not_get_rebound");
        if !crate::alone(THIS, &[]) {
            return;
        }
        static SLOT: AtomicUsize = AtomicUsize::new(0);
        static CREATIONS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn chain(out: *mut usize) -> HRESULT {
            CREATIONS.fetch_add(1, Relaxed);
            // SAFETY: the factory caller supplied room for one interface pointer.
            unsafe { game_input_create(out.cast()) }
        }

        // SAFETY: this isolated process owns an aligned, permanent stand-in IAT entry.
        unsafe { crate::bind_gameinput(SLOT.as_ptr()) }.unwrap();
        assert_eq!(SLOT.load(Relaxed), game_input_create as *const () as usize);
        let pad = PadState { buttons: A, ..PadState::REST };
        let keys = [0x0D, b'W'].into_iter().collect();
        publish(pad, keys);
        assert!(!SHIM_ACTIVE.load(Relaxed));
        assert_eq!(lock_state().pad_seq, 1, "unused shim must skip publication");

        SLOT.store(chain as *const () as usize, Relaxed);
        assert!(crate::imports().is_empty());
        assert!(external_gameinput_hooked());
        publish(pad, keys);
        assert_eq!(crate::engine::external_readings(), Some((Some(keys), Some(pad))));
        assert!(SHIM_ACTIVE.load(Relaxed));
        crate::frame::nothing();
        assert_eq!(crate::engine::external_readings(), Some((Some(Keys::default()), Some(PadState::REST))));
        assert_eq!(CREATIONS.load(Relaxed), 1);
    }

    /// A mod with a pad of its own, made of keys, as `GameInputCreate`'s replacement. `CHAINS`: it reads our pad too and keeps B for itself.
    mod its_own {
        use super::*;
        pub(super) static CHAINS: AtomicBool = AtomicBool::new(false);
        pub(super) static BUTTONS: AtomicU32 = AtomicU32::new(0);

        extern "system" fn current(_: *const Object, kind: u32, _: *const Device, out: *mut *const c_void) -> HRESULT {
            if kind & GAMEPAD_KIND == 0 {
                return READING_NOT_FOUND;
            }
            let mut buttons = BUTTONS.load(Relaxed);
            if CHAINS.load(Relaxed) {
                let mut ours: *const c_void = std::ptr::null();
                assert_eq!(current_reading(&SHIM.object, GAMEPAD_KIND, std::ptr::null(), &mut ours), S_OK);
                let mut state = GameInputGamepadState::default();
                assert!(reading_gamepad_state(ours.cast(), &mut state));
                reading_release(ours.cast());
                buttons |= state.buttons & !crate::pad::B;
            }
            let reading = Reading {
                vtable: &TABLE,
                refs: AtomicU32::new(1),
                device: &SHIM.devices[PAD],
                sequence: 1,
                timestamp: 1,
                value: ReadingValue::Pad(GameInputGamepadState { buttons, ..Default::default() }),
            };
            // SAFETY: the caller's place for one pointer.
            unsafe { out.write(Box::into_raw(Box::new(reading)).cast()) };
            S_OK
        }

        extern "system" fn state(this: *const Reading, out: *mut GameInputGamepadState) -> bool {
            let Some(ReadingValue::Pad(state)) = reading_ref(this).map(|r| &r.value) else { return false };
            // SAFETY: the caller's place for the state.
            unsafe { out.write(*state) };
            true
        }

        static TABLE: Table<25> = {
            let mut table = [reading_nothing as *const (); 25];
            table[0x10 / 8] = reading_release as *const ();
            table[0xb0 / 8] = state as *const ();
            Table(table)
        };
        static INPUT: Table<22> = {
            let mut table = [no_interface as *const (); 22];
            table[0x10 / 8] = add_ref as *const ();
            table[0x20 / 8] = current as *const ();
            Table(table)
        };
        static OBJECT: Object = Object { vtable: &INPUT };

        pub(super) unsafe extern "system" fn create(out: *mut *const Object) -> HRESULT {
            // SAFETY: the caller's place for one pointer.
            unsafe { out.write(&OBJECT) };
            S_OK
        }
    }

    #[test]
    fn a_mods_own_pad_does_not_take_the_players_controller_away() {
        use crate::pad::{B, X};
        use std::sync::atomic::AtomicUsize;

        if !crate::alone(concat!(module_path!(), "::a_mods_own_pad_does_not_take_the_players_controller_away"), &[]) {
            return;
        }
        static SLOT: AtomicUsize = AtomicUsize::new(0);
        // SAFETY: this isolated process owns an aligned, permanent stand-in IAT entry.
        unsafe { crate::bind_gameinput(SLOT.as_ptr()) }.unwrap();
        SLOT.store(its_own::create as *const () as usize, Relaxed);
        let host = PadState { buttons: A | B, right_trigger: 1.0, left_x: -0.75, ..PadState::REST };

        // It never looks at ours: a pad at rest leaves the controller as it is, and its own presses are added.
        assert_eq!(crate::frame::through_mod(host, Keys::default()), (None, Some(host)));
        its_own::BUTTONS.store(X, Relaxed);
        assert_eq!(crate::frame::through_mod(host, Keys::default()), (None, Some(PadState { buttons: A | B | X, ..host })));
        assert_eq!(crate::frame::through_mod(PadState::REST, Keys::default()).1, Some(PadState { buttons: X, ..PadState::REST }));

        // It makes its pad of ours: what it leaves out stays out.
        its_own::CHAINS.store(true, Relaxed);
        assert_eq!(crate::frame::through_mod(host, Keys::default()).1, Some(PadState { buttons: A | X, ..PadState::REST }));
    }

    /// A mod that replaces methods in the shim's own tables and calls the ones it found there.
    mod in_place {
        use super::*;
        use std::sync::atomic::AtomicUsize;
        use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};

        pub(super) static CHANGES: AtomicBool = AtomicBool::new(false);
        pub(super) static CALLS: AtomicUsize = AtomicUsize::new(0);

        pub(super) extern "system" fn current(this: *const Object, kind: u32, device: *const Device, out: *mut *const c_void) -> HRESULT {
            CALLS.fetch_add(1, Relaxed);
            current_reading(this, kind, device, out)
        }

        pub(super) extern "system" fn state(this: *const Reading, out: *mut GameInputGamepadState) -> bool {
            let read = reading_gamepad_state(this, out);
            if read && CHANGES.load(Relaxed) {
                // SAFETY: just written by the original.
                unsafe {
                    (*out).buttons = crate::pad::X;
                    (*out).left_x = 0.0;
                }
            }
            read
        }

        /// Replaces one entry of a table of the shim's.
        pub(super) fn patch<const N: usize>(table: &'static Table<N>, offset: usize, with: *const ()) {
            let slot = (&raw const table.0[offset / size_of::<usize>()]).cast_mut();
            let mut old = 0;
            // SAFETY: an entry of a static table, in a process of this test's own.
            unsafe {
                assert_ne!(VirtualProtect(slot.cast(), size_of::<usize>(), PAGE_READWRITE, &mut old), 0);
                std::ptr::write_volatile(slot, with);
                assert_ne!(VirtualProtect(slot.cast(), size_of::<usize>(), old, &mut old), 0);
            }
        }
    }

    #[test]
    fn tables_nobody_touched_are_not_wrapped() {
        assert!(!shim_wrapped());
    }

    #[test]
    fn a_wrapper_in_the_shims_own_tables_is_read_through() {
        if !crate::alone(concat!(module_path!(), "::a_wrapper_in_the_shims_own_tables_is_read_through"), &[]) {
            return;
        }
        static SLOT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        // SAFETY: this isolated process owns an aligned, permanent stand-in IAT entry.
        unsafe { crate::bind_gameinput(SLOT.as_ptr()) }.unwrap();
        assert!(!shim_wrapped());
        assert_eq!(crate::engine::external_readings(), None);
        // Such a mod asks for the interface first.
        let mut object: *const Object = std::ptr::null();
        // SAFETY: room for one interface pointer.
        assert_eq!(unsafe { game_input_create(&mut object) }, S_OK);

        // The reading's table alone counts too.
        in_place::patch(&READING_VTABLE, 0xb0, in_place::state as *const ());
        assert!(shim_wrapped());
        in_place::patch(&INPUT_VTABLE, 0x20, in_place::current as *const ());
        assert!(shim_wrapped() && !external_gameinput_hooked());

        let pad = PadState { buttons: A, left_x: -0.5, ..PadState::REST };
        let keys: Keys = [b'W'].into_iter().collect();
        assert_eq!(crate::frame::through_wrapper(pad, keys), (Some(keys), Some(pad)));
        in_place::CHANGES.store(true, Relaxed);
        let changed = PadState { buttons: crate::pad::X, ..PadState::REST };
        assert_eq!(crate::frame::through_wrapper(pad, keys), (Some(keys), Some(changed)));
        assert_eq!(in_place::CALLS.load(Relaxed), 4, "once for the keys and once for the pad of each frame");
    }

    #[test]
    fn a_pad_counts_as_chained_only_while_it_is_read() {
        assert!(!chained(0, 0) && !chained(0, 100), "never read");
        assert!(chained(1, 0) && chained(11, 10 + PAD_READ_RECENTLY));
        assert!(!chained(11, 11 + PAD_READ_RECENTLY), "read once at the start, and not since");
        assert!(chained(20, 10), "read by another thread just now");
    }

    #[test]
    fn external_hook_detection_distinguishes_shim_from_replacement() {
        assert!(!is_external_hook_fn(0));
        assert!(!is_external_hook_fn(game_input_create as *const () as usize));
        assert!(is_external_hook_fn(0xdead_beef));
    }
}
