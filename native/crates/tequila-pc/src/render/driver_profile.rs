//! A setting of NVIDIA's driver for this program: more room for programs on the card.
//!
//! The driver keeps settings by program ("profiles", which its control panel shows too). One of them has no name in NVIDIA's own list, [`SETTING`]:
//! the bytes the driver keeps programs in, 512 MiB if nothing is set. It has been seen to crash with that when a program has as many of them as this
//! game. It is read here once at the start, and written if it is less than [`ENOUGH`]. The driver lets only an administrator write it, so the line in
//! the log says what to do if it is too little; it stays when this program is gone.
//!
//! The separate ReBAR profile request can take effect on a later launch. Its size setting is
//! a minimum we request, not a guarantee that a particular GPU_UPLOAD allocation will fit.
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Once, OnceLock};

use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{Interface, w};

pub(super) const NVIDIA: u32 = 0x10de;

const SETTING: u32 = 0x001a_bc0f;
const ENOUGH: u32 = 1 << 30;
// NVIDIA DRS Resizable BAR settings from Nerr / beef-71 ed98906 (GPL-3.0-or-later).
const RBAR_FEATURE: u32 = 0x000f_00ba;
const RBAR_OPTIONS: u32 = 0x000f_00bb;
const RBAR_SIZE_LIMIT: u32 = 0x000f_00ff;
const RBAR_MIN_SIZE: u64 = 1 << 30;
const DWORD: u32 = 0;
const BINARY: u32 = 1;
/// The profile a program without one gets.
const PROFILE: &str = "Tequila";
/// `NvAPI_D3D_GetSleepStatus`: also says how many frames the driver shows for each one drawn.
const GET_SLEEP_STATUS: u32 = 0xaef9_6ca1;
/// Takes a forced number of frames back, given an otherwise empty structure. Not in NVAPI's headers.
const CLEAR_FG_MULTIPLIER: u32 = 0xb9f6_faff;

/// Answers of the driver's that mean something here.
const NO_SUCH_SETTING: i32 = -160;
const NO_SUCH_PROFILE: i32 = -163;
const NO_SUCH_PROGRAM: i32 = -166;
const ADMINISTRATORS_ONLY: i32 = -137;

type Text = [u16; 2048];
type Handle = *mut c_void;

#[repr(C)]
struct Profile {
    version: u32,
    name: Text,
    cards: u32,
    predefined: u32,
    programs: u32,
    settings: u32,
}

#[repr(C)]
struct Program {
    version: u32,
    predefined: u32,
    name: Text,
    friendly: Text,
    launcher: Text,
}

/// (Its values are a number, a text or bytes, whichever is longest.)
#[repr(C)]
struct Setting {
    version: u32,
    name: Text,
    id: u32,
    kind: u32,
    place: u32,
    predefined_now: u32,
    predefined_valid: u32,
    predefined: [u32; 1025],
    value: [u32; 1025],
}

/// `NV_GET_SLEEP_STATUS_PARAMS_V1`, with the multiplier named among its reserved bytes.
#[repr(C)]
struct SleepStatus {
    version: u32,
    low_latency: u8,
    fs_vrr: u8,
    cpl_vsync: u8,
    interval_us: u32,
    game_sleep: u8,
    reserved: u8,
    multiplier: u8,
    rest: [u8; 121],
}

#[repr(C)]
struct ClearMultiplier {
    version: u32,
    rest: [u32; 11],
}

const _: () = assert!(size_of::<Profile>() == 4116 && size_of::<Program>() == 12296 && size_of::<Setting>() == 12320);
const _: () = assert!(size_of::<SleepStatus>() == 0x88 && size_of::<ClearMultiplier>() == 0x30);

/// A structure of the driver's: numbers throughout, with its version (which has its size in it).
fn empty<T>() -> Box<T> {
    // SAFETY: only the structures above are made, for which noughts are fine; each begins with its version.
    unsafe {
        let mut new: Box<T> = Box::new(std::mem::zeroed());
        (&raw mut *new).cast::<u32>().write(size_of::<T>() as u32 | 1 << 16);
        new
    }
}

fn text(from: &str) -> Option<Text> {
    let mut to = [0; 2048];
    let mut n = 0;
    for c in from.encode_utf16() {
        *to[..2047].get_mut(n)? = c;
        n += 1;
    }
    Some(to)
}

/// Why it did not work, with the driver's answer if it gave one.
pub(super) struct Refused(pub(super) String, i32);

impl<T: Into<String>> From<T> for Refused {
    fn from(why: T) -> Refused {
        Refused(why.into(), 0)
    }
}

/// The driver's functions, by their numbers.
#[derive(Clone, Copy)]
pub(super) struct Driver(unsafe extern "C" fn(u32) -> *const c_void);

impl Driver {
    pub(super) fn load() -> Result<Driver, Refused> {
        // SAFETY: the driver's library from Windows' folder, for good; its one export has this signature.
        unsafe {
            let library = LoadLibraryExW(w!("nvapi64.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).map_err(|e| format!("nvapi64.dll: {e}"))?;
            let query = super::streamline::lookup()(library.0, c"nvapi_QueryInterface".as_ptr().cast()).ok_or("nvapi64.dll has no nvapi_QueryInterface")?;
            let driver = Driver(std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "C" fn(u32) -> *const c_void>(query));
            let begin: unsafe extern "C" fn() -> i32 = driver.get(0x0150_e828)?;
            good(begin(), "NvAPI_Initialize")?;
            Ok(driver)
        }
    }

    /// Function `id`.
    ///
    /// # Safety
    /// `F` is the type of a pointer to it.
    pub(super) unsafe fn get<F: Copy>(&self, id: u32) -> Result<F, Refused> {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        // SAFETY: the driver's question for its own functions, and the caller's word for the type.
        unsafe {
            let at = (self.0)(id);
            if at.is_null() { Err(format!("the driver has no function {id:#010x}").into()) } else { Ok(std::mem::transmute_copy(&at)) }
        }
    }
}

fn good(answer: i32, what: &str) -> Result<(), Refused> {
    if answer == 0 { Ok(()) } else { Err(Refused(format!("{what}: {answer}"), answer)) }
}

/// How busy the card was in the last moments, in percent: with everything that draws, not only the game.
pub(super) fn busy() -> Option<f32> {
    #[repr(C)]
    struct States {
        version: u32,
        flags: u32,
        /// For the card's parts, the one that draws first: whether there is a number, and the number.
        parts: [[u32; 2]; 8],
    }
    type Ask = unsafe extern "C" fn(Handle, *mut States) -> i32;
    /// (A card of the driver's is a place in memory.)
    static CARD: OnceLock<Option<(Ask, usize)>> = OnceLock::new();
    let card = || -> Result<(Ask, usize), Refused> {
        let driver = Driver::load()?;
        // SAFETY: the driver's functions as its header has them, with room for as many cards as there can be.
        unsafe {
            let cards: unsafe extern "C" fn(*mut [Handle; 64], *mut u32) -> i32 = driver.get(0xe5ac_921f)?;
            let (mut all, mut n) = ([std::ptr::null_mut(); 64], 0);
            good(cards(&mut all, &mut n), "NvAPI_EnumPhysicalGPUs")?;
            if n == 0 { Err("no card of NVIDIA's".into()) } else { Ok((driver.get::<Ask>(0x60de_d2ed)?, all[0] as usize)) }
        }
    };
    let &(ask, of) = CARD.get_or_init(|| card().ok()).as_ref()?;
    let mut states = States { version: size_of::<States>() as u32 | 1 << 16, flags: 0, parts: [[0; 2]; 8] };
    // SAFETY: as above; the structure says its size.
    let answer = unsafe { ask(of as Handle, &mut states) };
    (answer == 0 && states.parts[0][0] & 1 != 0).then_some(states.parts[0][1] as f32)
}

/// 0 is what the driver says when it was told nothing: one frame shown for each one drawn.
fn fg_multiplier(raw: u8) -> u32 {
    u32::from(raw.max(1))
}

fn read_sleep_status(read: impl FnOnce(&mut SleepStatus) -> i32) -> Result<Box<SleepStatus>, Refused> {
    let mut status = empty::<SleepStatus>();
    good(read(&mut status), "NvAPI_D3D_GetSleepStatus")?;
    Ok(status)
}

/// Clears only a multiplier above one. The multiplier and frame interval (µs) there were, if it was cleared.
fn clear_forced(read: impl FnOnce(&mut SleepStatus) -> i32, clear: impl FnOnce(&mut ClearMultiplier) -> i32) -> Result<Option<(u32, u32)>, Refused> {
    let status = read_sleep_status(read)?;
    let multiplier = fg_multiplier(status.multiplier);
    if multiplier == 1 {
        return Ok(None);
    }
    good(clear(&mut empty::<ClearMultiplier>()), "clearing the frame generation multiplier")?;
    Ok(Some((multiplier, status.interval_us)))
}

#[derive(Clone, Copy)]
struct FgCalls {
    status: unsafe extern "C" fn(*mut c_void, *mut SleepStatus) -> i32,
    /// (Not every driver has it.)
    clear: Option<unsafe extern "C" fn(*mut c_void, *mut ClearMultiplier) -> i32>,
}

/// `LARP_NV_CLEAR_FORCED_FG=1`. Off without it: who turned Smooth Motion on in NVIDIA's own app wants to keep it, and the function that clears it is
/// in none of NVIDIA's headers.
fn clears_forced() -> bool {
    std::env::var("LARP_NV_CLEAR_FORCED_FG").is_ok_and(|v| v.trim() == "1")
}

/// None unless it is asked for ([`clears_forced`]), on another vendor's card, without NVAPI or its function, and in test programs. Why is logged once.
fn fg_calls(vendor: u32) -> Option<FgCalls> {
    static CALLS: OnceLock<Option<FgCalls>> = OnceLock::new();
    if cfg!(test) || vendor != NVIDIA {
        return None;
    }
    *CALLS.get_or_init(|| {
        if !clears_forced() {
            return None;
        }
        let load = || -> Result<FgCalls, Refused> {
            let driver = Driver::load()?;
            // SAFETY: both take the device and a structure which says its version.
            unsafe { Ok(FgCalls { status: driver.get(GET_SLEEP_STATUS)?, clear: driver.get(CLEAR_FG_MULTIPLIER).ok() }) }
        };
        load().inspect_err(|Refused(why, _)| tracing::info!("PC renderer: cannot check for a driver-forced frame generation multiplier: {why}")).ok()
    })
}

fn fg_refused(why: &str) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| tracing::warn!("PC renderer: could not check or clear the driver's frame generation multiplier: {why}"));
}

/// The driver can force a multiplier at any time, so it is looked for again after this many frames.
pub(crate) const FG_RECHECK_INTERVAL_FRAMES: u32 = 120;

/// Frames left until the next look.
static FG_RECHECK_COUNTDOWN: AtomicU32 = AtomicU32::new(FG_RECHECK_INTERVAL_FRAMES);

/// Counts one frame. True when the interval has run out, which starts it again.
fn fg_recheck_due(countdown: &AtomicU32) -> bool {
    let next = |left| if left <= 1 { FG_RECHECK_INTERVAL_FRAMES } else { left - 1 };
    // (The closure always gives a value, so the update cannot fail.)
    countdown.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| Some(next(left))).is_ok_and(|left| left <= 1)
}

/// For every frame: asks the driver only once in [`FG_RECHECK_INTERVAL_FRAMES`]. Frames with `fg_active` (this program's own frame generation, whose
/// multiplier the driver may report) are neither counted nor looked at. The multiplier that was cleared, if one was.
#[allow(dead_code)]
pub(crate) fn maybe_recheck_driver_fg_multiplier(vendor: u32, device: &ID3D12Device, fg_active: bool) -> Option<u32> {
    if fg_active || !fg_recheck_due(&FG_RECHECK_COUNTDOWN) {
        return None;
    }
    clear_driver_fg_multiplier(vendor, device)
}

/// For when frame generation starts or is switched: starts the interval again and, unless `fg_active`, clears at once.
#[allow(dead_code)]
pub(crate) fn recheck_driver_fg_multiplier_now(vendor: u32, device: &ID3D12Device, fg_active: bool) -> Option<u32> {
    FG_RECHECK_COUNTDOWN.store(FG_RECHECK_INTERVAL_FRAMES, Ordering::Relaxed);
    if fg_active {
        return None;
    }
    clear_driver_fg_multiplier(vendor, device)
}

/// The number of frames the driver says it shows for each one drawn (1: no more than drawn). None if it cannot be asked.
#[allow(dead_code)]
pub(crate) fn check_driver_fg_multiplier(vendor: u32, device: &ID3D12Device) -> Option<u32> {
    let calls = fg_calls(vendor)?;
    // SAFETY: the caller's live device, and a structure of the version it names.
    read_sleep_status(|status| unsafe { (calls.status)(device.as_raw(), status) }).map(|status| fg_multiplier(status.multiplier)).map_err(|Refused(why, _)| fg_refused(&why)).ok()
}

/// Takes back a multiplier above one. Only for when the game itself is not generating frames, as its own multiplier may be reported too.
/// The multiplier that was cleared; None if there was nothing to clear or the driver did not do it.
#[allow(dead_code)]
pub(crate) fn clear_driver_fg_multiplier(vendor: u32, device: &ID3D12Device) -> Option<u32> {
    let calls = fg_calls(vendor)?;
    let Some(clear) = calls.clear else {
        fg_refused("the driver has no function to clear it");
        return None;
    };
    // SAFETY: the caller's live device, and structures of the versions they name.
    let cleared = clear_forced(|status| unsafe { (calls.status)(device.as_raw(), status) }, |params| unsafe { clear(device.as_raw(), params) });
    match cleared {
        Ok(Some((multiplier, interval_us))) => {
            static ONCE: Once = Once::new();
            ONCE.call_once(|| tracing::info!("PC renderer: cleared the driver's forced {multiplier}x frame generation (frame interval {interval_us} µs)"));
            Some(multiplier)
        }
        Ok(None) => None,
        Err(Refused(why, _)) => {
            fg_refused(&why);
            None
        }
    }
}

/// A binary DRS value starts with its byte count. Leave larger limits and unknown types intact.
fn rebar_update(id: u32, current: Option<&Setting>) -> Result<Option<Box<Setting>>, Refused> {
    let mut setting = empty::<Setting>();
    setting.id = id;
    match id {
        RBAR_FEATURE | RBAR_OPTIONS => {
            if let Some(old) = current {
                if old.kind != DWORD {
                    return Err("expected a DWORD".into());
                }
                if old.value[0] == 1 {
                    return Ok(None);
                }
            }
            setting.kind = DWORD;
            setting.value[0] = 1;
        }
        RBAR_SIZE_LIMIT => {
            if let Some(old) = current {
                if old.kind != BINARY || old.value[0] != 8 {
                    return Err("expected an eight-byte ReBAR limit".into());
                }
                let bytes = u64::from(old.value[1]) | (u64::from(old.value[2]) << 32);
                if bytes >= RBAR_MIN_SIZE {
                    return Ok(None);
                }
            }
            setting.kind = BINARY;
            setting.value[..3].copy_from_slice(&[8, RBAR_MIN_SIZE as u32, (RBAR_MIN_SIZE >> 32) as u32]);
        }
        _ => return Err("unknown ReBAR setting".into()),
    }
    Ok(Some(setting))
}

/// Only save changes accepted by the driver. A later launch reads the persisted
/// values again, including any larger limit supplied by the user or the driver.
fn apply_rebar(mut read: impl FnMut(u32, &mut Setting) -> i32, mut write: impl FnMut(&mut Setting) -> i32, save: impl FnOnce() -> i32) {
    let mut changed = 0;
    for id in [RBAR_FEATURE, RBAR_OPTIONS, RBAR_SIZE_LIMIT] {
        let mut update = || -> Result<bool, Refused> {
            let mut cur = empty::<Setting>();
            let current = match read(id, &mut cur) {
                NO_SUCH_SETTING => None,
                answer => {
                    good(answer, "NvAPI_DRS_GetSetting")?;
                    Some(&*cur)
                }
            };
            let Some(mut value) = rebar_update(id, current)? else { return Ok(false) };
            good(write(&mut value), "NvAPI_DRS_SetSetting")?;
            Ok(true)
        };
        match update() {
            Ok(true) => changed += 1,
            Ok(false) => {}
            Err(Refused(why, code)) => {
                let need = if code == ADMINISTRATORS_ONLY { " (administrator required)" } else { "" };
                tracing::warn!("PC renderer: could not update NVIDIA ReBAR setting {id:#010x}{need}: {why}");
            }
        }
    }
    if changed != 0 {
        match good(save(), "NvAPI_DRS_SaveSettings") {
            Ok(()) => tracing::info!("PC renderer: saved {changed} NVIDIA ReBAR profile changes for the next launch"),
            Err(Refused(why, code)) => {
                let need = if code == ADMINISTRATORS_ONLY { " (administrator required)" } else { "" };
                tracing::warn!("PC renderer: could not save NVIDIA ReBAR profile changes{need}: {why}");
            }
        }
    }
}

/// Sees to it that this program's profile has [`ENOUGH`], or `exactly` that. The value there was, and the one there is now.
fn set(driver: Driver, exactly: Option<u32>) -> Result<(u32, u32), Refused> {
    let path = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut whole = path.to_str().and_then(text).ok_or("the program's path is too long for the driver")?;
    let name = path.file_name().and_then(|n| n.to_str()).and_then(text).ok_or("the program's name is too long for the driver")?;
    // SAFETY: the driver's functions as its header has them; every pointer is to a value of ours that lives through the call.
    unsafe {
        let open: unsafe extern "C" fn(*mut Handle) -> i32 = driver.get(0x0694_d52e)?;
        let close: unsafe extern "C" fn(Handle) -> i32 = driver.get(0xdad9_cff8)?;
        let mut all: Handle = std::ptr::null_mut();
        good(open(&mut all), "NvAPI_DRS_CreateSession")?;
        let done = in_session(&driver, all, &mut whole, name, exactly);
        if let Err(Refused(why, _)) = good(close(all), "NvAPI_DRS_DestroySession") {
            tracing::warn!("PC renderer: could not close NVIDIA profile session: {why}");
        }
        if exactly.is_none() {
            super::startup_profiles::begin(driver.0);
        }
        done
    }
}

/// # Safety
/// `all` is an open session.
unsafe fn in_session(driver: &Driver, all: Handle, whole: &mut Text, name: Text, exactly: Option<u32>) -> Result<(u32, u32), Refused> {
    // SAFETY: as in `set`.
    unsafe {
        let load: unsafe extern "C" fn(Handle) -> i32 = driver.get(0x375d_bd6b)?;
        let save: unsafe extern "C" fn(Handle) -> i32 = driver.get(0xfcbc_7e14)?;
        let find: unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Program) -> i32 = driver.get(0xeee5_66b2)?;
        let by_name: unsafe extern "C" fn(Handle, *mut u16, *mut Handle) -> i32 = driver.get(0x7e4a_9a0b)?;
        let new_profile: unsafe extern "C" fn(Handle, *mut Profile, *mut Handle) -> i32 = driver.get(0xcc17_6068)?;
        let new_program: unsafe extern "C" fn(Handle, Handle, *mut Program) -> i32 = driver.get(0x4347_a9de)?;
        let read: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32 = driver.get(0x73bf_8338)?;
        let write: unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32 = driver.get(0x577d_d202)?;
        good(load(all), "NvAPI_DRS_LoadSettings")?;
        let mut profile: Handle = std::ptr::null_mut();
        let found = find(all, whole.as_mut_ptr(), &mut profile, &mut *empty::<Program>());
        let new = found == NO_SUCH_PROGRAM;
        if new {
            let mut ours = text(PROFILE).ok_or("a name")?;
            let there = by_name(all, ours.as_mut_ptr(), &mut profile);
            if there == NO_SUCH_PROFILE {
                let mut made = empty::<Profile>();
                made.name = ours;
                good(new_profile(all, &mut *made, &mut profile), "NvAPI_DRS_CreateProfile")?;
            } else {
                good(there, "NvAPI_DRS_FindProfileByName")?;
            }
            let mut program = empty::<Program>();
            program.name = name;
            good(new_program(all, profile, &mut *program), "NvAPI_DRS_CreateApplication")?;
        } else {
            good(found, "NvAPI_DRS_FindApplicationByName")?;
        }
        let mut setting = empty::<Setting>();
        let before = match read(all, profile, SETTING, &mut *setting) {
            NO_SUCH_SETTING => 0,
            answer => {
                good(answer, "NvAPI_DRS_GetSetting")?;
                if setting.kind != DWORD {
                    return Err("expected a DWORD for the NVIDIA shader heap size".into());
                }
                setting.value[0]
            }
        };
        let now = exactly.unwrap_or_else(|| before.max(ENOUGH));
        if now != before {
            let mut setting = empty::<Setting>();
            (setting.id, setting.value[0]) = (SETTING, now);
            good(write(all, profile, &mut *setting), "NvAPI_DRS_SetSetting")?;
        }
        // Save the original shader-heap request independently. DRS can refuse a protected ReBAR
        // setting at save time, even when SetSetting succeeded.
        if new || now != before {
            good(save(all), "NvAPI_DRS_SaveSettings")?;
        }
        // Explicit shader-heap edits must not also change ReBAR.
        if exactly.is_none() && super::dlss_inputs::says("LARP_PC_REBAR_PROFILE") {
            apply_rebar(|id, cur| read(all, profile, id, cur), |value| write(all, profile, value), || save(all));
        }
        Ok((before, now))
    }
}

/// So much from the next start on, as the player asks.
pub(super) fn keep_room(mib: u32) -> Result<(), String> {
    Driver::load().and_then(|driver| set(driver, Some(mib << 20))).map(|_| ()).map_err(|Refused(why, _)| why)
}

/// Before the device is made: the setting is there from here on. If it cannot be, the game runs all the same, and the log says what to do. (Test
/// programs leave the driver's settings alone.) The answer may come beside the device ([`super::driver_cache_eh`]). The driver's library is loaded here
/// all the same, where other programs' changes to it expect that.
pub(super) fn ask_for_room() {
    if cfg!(test) {
        return;
    }
    match Driver::load() {
        Ok(driver) => super::driver_cache_eh::begin(move || told(set(driver, None))),
        Err(why) => told(Err(why)),
    }
}

/// What came of it, for the log and the menu.
fn told(there: Result<(u32, u32), Refused>) {
    if let Ok((before, _)) = &there {
        crate::session::room_for_programs(*before);
    }
    match there {
        Ok((before, now)) if before == now => tracing::info!("PC renderer: the driver keeps {} MiB for this program's programs", now >> 20),
        Ok((before, now)) => {
            tracing::info!("PC renderer: the driver is to keep {} MiB for this program's programs ({} MiB before); from the next start on for certain", now >> 20, before >> 20);
        }
        Err(Refused(why, ADMINISTRATORS_ONLY)) => {
            crate::advice::driver_keeps_little_room();
            tracing::warn!(
            "PC renderer: the driver should keep more room for this program's programs, and only an administrator may say so ({why}): start it as administrator once, or put \
             {ENOUGH:#010x} into setting {SETTING:#010x} of its profile"
            );
        }
        Err(Refused(why, _)) => tracing::warn!("PC renderer: the driver could not be asked to keep more room for this program's programs: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rebar_is_saved_once_and_subsequent_launches_are_read_only() {
        let mut saved = std::collections::BTreeMap::new();
        let mut saves = 0;
        apply_rebar(
            |_, _| NO_SUCH_SETTING,
            |setting| {
                saved.insert(setting.id, (setting.kind, setting.value));
                0
            },
            || {
                saves += 1;
                0
            },
        );
        assert_eq!((saved.len(), saves), (3, 1));
        assert_eq!(saved[&RBAR_SIZE_LIMIT].1[..3], [8, 1 << 30, 0]);
        for high in [0, 1] {
            saved.get_mut(&RBAR_SIZE_LIMIT).unwrap().1[2] = high;
            apply_rebar(
                |id, setting| {
                    (setting.kind, setting.value) = saved[&id];
                    0
                },
                |_| panic!("rewrote a sufficient profile"),
                || panic!("saved an unchanged profile"),
            );
        }
    }

    #[test]
    fn refused_or_malformed_rebar_settings_cannot_trigger_an_empty_save() {
        apply_rebar(
            |id, setting| match id {
                RBAR_FEATURE => NO_SUCH_SETTING,
                RBAR_OPTIONS => ADMINISTRATORS_ONLY,
                _ => {
                    setting.kind = BINARY;
                    setting.value[0] = u32::MAX;
                    0
                }
            },
            |setting| {
                assert_eq!(setting.id, RBAR_FEATURE);
                ADMINISTRATORS_ONLY
            },
            || panic!("no setting was accepted"),
        );
    }

    #[test]
    fn rebar_settings_are_typed_idempotent_and_never_lower_a_larger_limit() {
        for id in [RBAR_FEATURE, RBAR_OPTIONS, RBAR_SIZE_LIMIT] {
            let mut value = rebar_update(id, None).ok().flatten().unwrap();
            assert_eq!(value.id, id);
            assert!(matches!(rebar_update(id, Some(&value)), Ok(None)));
            if id == RBAR_SIZE_LIMIT {
                assert_eq!(value.kind, BINARY);
                assert_eq!(value.value[..3], [8, 0x4000_0000, 0]);
                value.value[1] = 0;
                assert!(matches!(rebar_update(id, Some(&value)), Ok(Some(_))));
                value.value[2] = 1;
                assert!(matches!(rebar_update(id, Some(&value)), Ok(None)));
                value.value[0] = 4;
                assert!(rebar_update(id, Some(&value)).is_err());
            } else {
                assert_eq!((value.kind, value.value[0]), (DWORD, 1));
                value.kind = BINARY;
                assert!(rebar_update(id, Some(&value)).is_err());
            }
        }
    }

    #[test]
    fn frame_generation_structures_have_the_drivers_layout() {
        use std::mem::offset_of;
        assert_eq!((size_of::<SleepStatus>(), size_of::<ClearMultiplier>()), (136, 48));
        assert_eq!((empty::<SleepStatus>().version, empty::<ClearMultiplier>().version), (0x1_0088, 0x1_0030));
        assert_eq!((offset_of!(SleepStatus, interval_us), offset_of!(SleepStatus, multiplier)), (8, 14));
        assert_eq!(empty::<ClearMultiplier>().rest, [0; 11]);
    }

    #[test]
    fn only_a_multiplier_above_one_is_cleared() {
        assert_eq!([0, 1, 2, 4].map(fg_multiplier), [1, 1, 2, 4]);
        for raw in [0, 1] {
            let kept = clear_forced(
                |status| {
                    status.multiplier = raw;
                    0
                },
                |_| panic!("nothing is forced"),
            );
            assert!(matches!(kept, Ok(None)));
        }
        let cleared = clear_forced(
            |status| {
                (status.multiplier, status.interval_us) = (3, 8333);
                0
            },
            |_| 0,
        );
        assert!(matches!(cleared, Ok(Some((3, 8333)))));
    }

    #[test]
    fn the_driver_is_asked_again_once_an_interval() {
        let countdown = AtomicU32::new(FG_RECHECK_INTERVAL_FRAMES);
        for _ in 0..2 {
            assert!((1..FG_RECHECK_INTERVAL_FRAMES).all(|_| !fg_recheck_due(&countdown)));
            assert_eq!(countdown.load(Ordering::Relaxed), 1);
            assert!(fg_recheck_due(&countdown));
            assert_eq!(countdown.load(Ordering::Relaxed), FG_RECHECK_INTERVAL_FRAMES);
        }
        countdown.store(0, Ordering::Relaxed);
        assert!(fg_recheck_due(&countdown));
        assert_eq!(countdown.load(Ordering::Relaxed), FG_RECHECK_INTERVAL_FRAMES);
    }

    #[test]
    fn unknown_answers_leave_the_multiplier_alone() {
        assert!(clear_forced(|_| -9999, |_| panic!("the status was not read")).is_err());
        let refused = clear_forced(
            |status| {
                status.multiplier = 2;
                0
            },
            |_| -9999,
        );
        assert!(refused.is_err());
    }

    #[test]
    fn the_drivers_structures_say_their_size_and_names_end() {
        assert_eq!((empty::<Profile>().version, empty::<Program>().version, empty::<Setting>().version), (0x1_1014, 0x1_3008, 0x1_3020));
        assert_eq!(text("ab").unwrap()[..3], [97, 98, 0]);
        assert_eq!(text(&"x".repeat(2047)).unwrap()[2045..], [120, 120, 0]);
        assert!(text(&"x".repeat(2048)).is_none());
    }
}
