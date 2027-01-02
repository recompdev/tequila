//! How warm the card is, for a line of the whole panel (`LARP_PANEL_GPU_TEMP`, not there by itself). Darner's (its `host/temps.rs`).
//!
//! NVIDIA's cards only: the driver's own `nvml.dll` is asked, on a thread of its own, once a second while the panel wants it. It is only asked: nothing
//! is set on the card. Any other card, a PC without that library, two cards alike and Wine have no line, for a value might be wrong.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Once, OnceLock};
use std::time::{Duration, Instant};

/// NVIDIA's PCI vendor id.
const NVIDIA: u32 = 0x10de;
/// [`CELSIUS`] before the first reading, and once there is no source.
const WAITING: u32 = u32::MAX;
const NONE: u32 = u32::MAX - 1;
/// How long after the panel last asked the reader keeps reading.
const ASKED_WITHIN: Duration = Duration::from_secs(3);
/// The time between two readings.
const EVERY: Duration = Duration::from_secs(1);
/// Failed readings in a row after which the reader gives up (the row goes).
const GIVE_UP_AFTER: u32 = 5;

/// The last reading in °C, or [`WAITING`] or [`NONE`].
static CELSIUS: AtomicU32 = AtomicU32::new(WAITING);
/// When the panel last asked, in milliseconds after [`epoch`] (plus one: 0 is never).
static ASKED: AtomicU64 = AtomicU64::new(0);
static STARTED: Once = Once::new();

/// The card's temperature as the panel tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reading {
    /// A source, not read yet (or its last reading failed).
    Waiting,
    /// No source on this PC: the row is left out.
    None,
    Celsius(u32),
}

fn reading_of(raw: u32) -> Reading {
    match raw {
        WAITING => Reading::Waiting,
        NONE => Reading::None,
        c => Reading::Celsius(c),
    }
}

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

fn millis() -> u64 {
    epoch().elapsed().as_millis() as u64 + 1
}

/// The card's temperature, as last read on the reader's thread; the first call starts the
/// reader. Reads only atomics after that: made for the panel's refresh.
pub(super) fn gpu() -> Reading {
    ASKED.store(millis(), Ordering::Relaxed);
    STARTED.call_once(start);
    reading_of(CELSIUS.load(Ordering::Relaxed))
}

/// The same for the strip: only a reading.
pub(crate) fn celsius() -> Option<u32> {
    match gpu() {
        Reading::Celsius(c) => Some(c),
        Reading::Waiting | Reading::None => None,
    }
}

/// How hot the row looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Heat {
    Waiting,
    Normal,
    Hot,
}

/// From this many °C up the row is in the warning colour (most cards slow themselves down
/// a little above it).
const HOT: u32 = 85;

/// The row's value for `reading`, or none for no row.
pub(super) fn row(reading: Reading) -> Option<(String, Heat)> {
    match reading {
        Reading::None => None,
        Reading::Waiting => Some(("-".to_owned(), Heat::Waiting)),
        Reading::Celsius(c) => {
            Some((format!("{c} °C"), if c >= HOT { Heat::Hot } else { Heat::Normal }))
        }
    }
}

/// A die temperature as NVML gives it, if it can be one: 0 and anything past what a card
/// survives are a failed sensor or a misread, not a temperature to show.
fn plausible(celsius: u32) -> Option<u32> {
    (1..=125).contains(&celsius).then_some(celsius)
}

/// Of NVML's cards (each its PCI device id, `device << 16 | vendor`, and subsystem id), the one
/// that is ours (`vendor`, `device`, `subsystem` as DXGI tells them): the only one that
/// matches, or none when none or several do (two cards alike could not be told apart).
fn pick(cards: &[(u32, u32)], (vendor, device, subsystem): (u32, u32, u32)) -> Option<usize> {
    let want = device << 16 | vendor;
    let mut matches = cards.iter().enumerate().filter(|&(_, &(id, sub))| id == want && (subsystem == 0 || sub == 0 || sub == subsystem));
    let first = matches.next()?.0;
    matches.next().is_none().then_some(first)
}

/// The card as NVIDIA's library calls it, for whoever asks that for more than the temperature (the journal). The library stays loaded.
pub(crate) fn card() -> Option<usize> {
    let ids = crate::render::figures::card_ids().filter(|ids| ids.0 == NVIDIA && !super::super::f1::base::rig::on_wine())?;
    Some(Nvml::load()?.device(ids)? as usize)
}

fn give_up(why: &str) {
    CELSIUS.store(NONE, Ordering::Relaxed);
    tracing::info!("panel: no GPU temperature ({why})");
}

fn start() {
    if super::super::f1::base::rig::on_wine() {
        return give_up("Wine");
    }
    let Some(card) = crate::render::figures::card_ids() else { return give_up("no card") };
    if card.0 != NVIDIA {
        return give_up("not an NVIDIA card");
    }
    if std::thread::Builder::new().name("pc-temperature".into()).spawn(move || run(card)).is_err() {
        give_up("no thread");
    }
}

fn run(card: (u32, u32, u32)) {
    let Some(nvml) = Nvml::load() else { return give_up("nvml.dll not found") };
    let Some(device) = nvml.device(card) else { return give_up("the card is not NVML's, or not only one of its cards") };
    tracing::info!("panel: GPU temperature from NVML");
    let mut failed = 0;
    loop {
        let asked = ASKED.load(Ordering::Relaxed);
        if millis().saturating_sub(asked) <= ASKED_WITHIN.as_millis() as u64 {
            match nvml.temperature(device).and_then(plausible) {
                Some(c) => {
                    CELSIUS.store(c, Ordering::Relaxed);
                    failed = 0;
                }
                None => {
                    failed += 1;
                    if failed >= GIVE_UP_AFTER {
                        return give_up("NVML stopped answering");
                    }
                    CELSIUS.store(WAITING, Ordering::Relaxed);
                }
            }
        }
        std::thread::sleep(EVERY);
    }
}

/// NVML's `nvmlPciInfo_t`.
#[repr(C)]
struct PciInfo {
    bus_id_legacy: [u8; 16],
    domain: u32,
    bus: u32,
    device: u32,
    pci_device_id: u32,
    pci_subsystem_id: u32,
    bus_id: [u8; 32],
}

type Device = *mut c_void;
type Init = unsafe extern "C" fn() -> i32;
type Count = unsafe extern "C" fn(*mut u32) -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Pci = unsafe extern "C" fn(Device, *mut PciInfo) -> i32;
type Temperature = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;

/// NVML's `NVML_SUCCESS` and `NVML_TEMPERATURE_GPU` (the die's sensor).
const SUCCESS: i32 = 0;
const SENSOR_GPU: u32 = 0;

/// The parts of NVML the reader calls, from the driver's library, kept loaded for the process's
/// life (and initialised once; never shut down while the reader may call it).
struct Nvml {
    count: Count,
    by_index: ByIndex,
    pci: Pci,
    temperature: Temperature,
}

impl Nvml {
    fn load() -> Option<Nvml> {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // The driver puts it in System32; older drivers in NVSMI under Program Files. Both by
        // their full place, never from the game's folder.
        let nvsmi = std::env::var("ProgramW6432").or_else(|_| std::env::var("ProgramFiles")).ok().map(|p| format!("{p}\\NVIDIA Corporation\\NVSMI\\nvml.dll"));
        // SAFETY: NUL-terminated names; System32 alone searched for the bare name.
        let mut module = unsafe { LoadLibraryExW(wide("nvml.dll").as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null()
            && let Some(path) = nvsmi.filter(|p| std::path::Path::new(p).is_file())
        {
            // SAFETY: a NUL-terminated full path.
            module = unsafe { LoadLibraryExW(wide(&path).as_ptr(), std::ptr::null_mut(), 0) };
        }
        if module.is_null() {
            return None;
        }
        // SAFETY: names of NVML's exports, each cast to its declared signature (nvml.h).
        unsafe {
            let get = |name: &std::ffi::CStr| GetProcAddress(module, name.as_ptr().cast());
            let init: Init = std::mem::transmute(get(c"nvmlInit_v2")?);
            let count: Count = std::mem::transmute(get(c"nvmlDeviceGetCount_v2")?);
            let by_index: ByIndex = std::mem::transmute(get(c"nvmlDeviceGetHandleByIndex_v2")?);
            let pci: Pci = std::mem::transmute(get(c"nvmlDeviceGetPciInfo_v3").or_else(|| get(c"nvmlDeviceGetPciInfo_v2"))?);
            let temperature: Temperature = std::mem::transmute(get(c"nvmlDeviceGetTemperature")?);
            (init() == SUCCESS).then_some(Nvml { count, by_index, pci, temperature })
        }
    }

    /// Our card among NVML's ([`pick`]).
    fn device(&self, card: (u32, u32, u32)) -> Option<Device> {
        let mut n = 0u32;
        // SAFETY: NVML initialised; room for the answer.
        if unsafe { (self.count)(&mut n) } != SUCCESS {
            return None;
        }
        let mut handles = Vec::new();
        let mut cards = Vec::new();
        for i in 0..n.min(64) {
            let mut handle: Device = std::ptr::null_mut();
            let mut info = PciInfo { bus_id_legacy: [0; 16], domain: 0, bus: 0, device: 0, pci_device_id: 0, pci_subsystem_id: 0, bus_id: [0; 32] };
            // SAFETY: an index below NVML's count; room for the answers.
            let ok = unsafe { (self.by_index)(i, &mut handle) == SUCCESS && (self.pci)(handle, &mut info) == SUCCESS };
            if ok {
                handles.push(handle);
                cards.push((info.pci_device_id, info.pci_subsystem_id));
            }
        }
        pick(&cards, card).map(|i| handles[i])
    }

    /// The die's temperature in °C.
    fn temperature(&self, device: Device) -> Option<u32> {
        let mut celsius = 0u32;
        // SAFETY: a handle NVML gave; room for the answer.
        (unsafe { (self.temperature)(device, SENSOR_GPU, &mut celsius) } == SUCCESS).then_some(celsius)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_raw_reading_tells_waiting_none_and_degrees_apart() {
        assert_eq!(reading_of(WAITING), Reading::Waiting);
        assert_eq!(reading_of(NONE), Reading::None);
        assert_eq!(reading_of(64), Reading::Celsius(64));
    }

    #[test]
    fn the_row_says_degrees_celsius_and_warns_when_hot() {
        assert_eq!(row(Reading::Celsius(64)), Some(("64 °C".to_owned(), Heat::Normal)));
        assert_eq!(row(Reading::Celsius(84)).map(|r| r.1), Some(Heat::Normal));
        assert_eq!(row(Reading::Celsius(85)).map(|r| r.1), Some(Heat::Hot));
    }

    #[test]
    fn no_source_means_no_row_and_a_source_not_read_yet_a_dash() {
        assert_eq!(row(Reading::None), None);
        assert_eq!(row(Reading::Waiting), Some(("-".to_owned(), Heat::Waiting)));
    }

    #[test]
    fn only_readings_a_card_can_have_are_shown() {
        assert_eq!(plausible(0), None);
        assert_eq!(plausible(1), Some(1));
        assert_eq!(plausible(72), Some(72));
        assert_eq!(plausible(125), Some(125));
        assert_eq!(plausible(126), None);
        assert_eq!(plausible(u32::MAX), None);
    }

    #[test]
    fn our_card_is_the_one_nvml_card_with_its_ids() {
        let rtx = (0x2c05 << 16 | NVIDIA, 0x1234_10de);
        let other = (0x2684 << 16 | NVIDIA, 0x5678_10de);
        // The one with our device id, among others.
        assert_eq!(pick(&[other, rtx], (NVIDIA, 0x2c05, 0x1234_10de)), Some(1));
        // A subsystem id either side does not know does not stand in the way.
        assert_eq!(pick(&[rtx], (NVIDIA, 0x2c05, 0)), Some(0));
        assert_eq!(pick(&[(rtx.0, 0)], (NVIDIA, 0x2c05, 0x1234_10de)), Some(0));
        // A different subsystem: another card of the same chip.
        assert_eq!(pick(&[rtx], (NVIDIA, 0x2c05, 0x9999_10de)), None);
        // Not there, or twice alike: none, rather than perhaps the wrong card.
        assert_eq!(pick(&[other], (NVIDIA, 0x2c05, 0x1234_10de)), None);
        assert_eq!(pick(&[rtx, rtx], (NVIDIA, 0x2c05, 0x1234_10de)), None);
        assert_eq!(pick(&[], (NVIDIA, 0x2c05, 0)), None);
    }

    #[test]
    fn the_pci_info_has_nvml_s_layout() {
        assert_eq!(size_of::<PciInfo>(), 68);
        assert_eq!(std::mem::offset_of!(PciInfo, pci_device_id), 28);
        assert_eq!(std::mem::offset_of!(PciInfo, bus_id), 36);
    }
}
