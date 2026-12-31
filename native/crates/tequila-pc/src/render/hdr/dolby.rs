// Copyright (C) 2026 the Coroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Windows Dolby Vision compatibility (`docs/PC_RENDER.md`, "HDR"). The game still puts out PQ over BT.2020; with "Use Dolby Vision mode" on,
//! Windows does the Dolby processing of that picture. All this does then is to take the HDR10 static metadata off the swap chain.
//!
//! Adapted from `presentation/hdr/dolby.rs` of Coroq v1.5.1: the three modes and the reading of the wire format of the window's screen. Here
//! Windows is asked again at each set of buffers, and nothing is kept over the screen.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::*};
use std::sync::mpsc::channel;
use std::time::Duration;

use windows::Devices::Display::Core::{DisplayManager, DisplayManagerOptions, DisplayWireFormatHdrMetadata};
use windows_sys::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};

/// The setting `dolby_vision` (`LARP_DOLBY_VISION`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    /// Only while Windows sends the window's screen Dolby Vision.
    Auto,
    On,
}

impl Mode {
    /// The one that a value of the setting stands for. (`on` is 1, as for any switch.)
    pub(crate) fn of(value: Option<f64>) -> Self {
        match value {
            Some(1.0) => Self::On,
            Some(2.0) => Self::Auto,
            _ => Self::Off,
        }
    }
}

/// What Windows sends a screen, as far as it matters here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wire {
    Unknown,
    /// SDR, HDR10 or HDR10+.
    Other,
    DolbyVision,
}

impl Wire {
    fn of(metadata: DisplayWireFormatHdrMetadata) -> Self {
        if metadata == DisplayWireFormatHdrMetadata::DolbyVisionLowLatency { Self::DolbyVision } else { Self::Other }
    }
}

static MODE: AtomicU8 = AtomicU8::new(Mode::Off as u8);

pub(crate) fn set(mode: Mode) {
    MODE.store(mode as u8, Relaxed);
}

fn mode() -> Mode {
    match MODE.load(Relaxed) {
        x if x == Mode::Auto as u8 => Mode::Auto,
        x if x == Mode::On as u8 => Mode::On,
        _ => Mode::Off,
    }
}

/// `wire` is asked only where the answer depends on it.
fn engages(mode: Mode, wire: impl FnOnce() -> Wire) -> bool {
    match mode {
        Mode::Off => false,
        Mode::On => true,
        Mode::Auto => wire() == Wire::DolbyVision,
    }
}

/// Whether the HDR10 metadata stays off the buffers that are being set up. `screen`: Windows' name for the screen the window is on.
pub(super) fn engaged(screen: impl FnOnce() -> Option<[u16; 32]>) -> bool {
    let mode = mode();
    let mut seen = Wire::Unknown;
    let engaged = engages(mode, || {
        seen = screen().map_or(Wire::Unknown, ask);
        seen
    });
    if mode != Mode::Off {
        tracing::info!("HDR: Windows Dolby Vision compatibility {mode:?}, wire format {seen:?}: {}", if engaged { "engaged" } else { "not engaged" });
    }
    engaged
}

/// The longest the setting up of the buffers waits for Windows' answer.
const PATIENCE: Duration = Duration::from_millis(500);

/// Asks on a thread of its own, so that a slow answer holds nothing up: it is [`Wire::Unknown`] then, and the next buffers ask again.
fn ask(screen: [u16; 32]) -> Wire {
    static ASKING: AtomicBool = AtomicBool::new(false);
    if ASKING.swap(true, AcqRel) {
        return Wire::Unknown;
    }
    let (send, receive) = channel();
    let spawned = std::thread::Builder::new().name("tequila-wire-format".into()).spawn(move || {
        let wire = read(&screen);
        ASKING.store(false, Release);
        let _ = send.send(wire);
    });
    if let Err(e) = spawned {
        ASKING.store(false, Release);
        tracing::warn!("HDR: no thread to ask Windows about the screen: {e}");
        return Wire::Unknown;
    }
    receive.recv_timeout(PATIENCE).unwrap_or_else(|_| {
        tracing::warn!("HDR: Windows has not said in time what it sends the screen");
        Wire::Unknown
    })
}

/// A card (its LUID's two halves) and one of its outputs.
type Target = (u32, i32, u32);

/// The output that shows the desktop's screen of this name (`\\.\DISPLAY1`).
fn target_of(screen: &[u16; 32]) -> Option<Target> {
    let name = |text: &[u16; 32]| String::from_utf16_lossy(text.split(|&c| c == 0).next().unwrap_or_default()).to_ascii_lowercase();
    let (mut paths, mut modes) = (0, 0);
    // SAFETY: plain questions; the lists are as long as Windows is told.
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != 0 {
            return None;
        }
        let mut path = vec![std::mem::zeroed::<DISPLAYCONFIG_PATH_INFO>(); paths as usize];
        let mut mode = vec![std::mem::zeroed::<DISPLAYCONFIG_MODE_INFO>(); modes as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), std::ptr::null_mut()) != 0 {
            return None;
        }
        path.iter().take(paths as usize).find_map(|p| {
            let mut source: DISPLAYCONFIG_SOURCE_DEVICE_NAME = std::mem::zeroed();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
            source.header.adapterId = p.sourceInfo.adapterId;
            source.header.id = p.sourceInfo.id;
            let its = DisplayConfigGetDeviceInfo((&raw mut source.header).cast()) == 0 && name(&source.viewGdiDeviceName) == name(screen);
            its.then(|| (p.targetInfo.adapterId.LowPart, p.targetInfo.adapterId.HighPart, p.targetInfo.id))
        })
    }
}

fn wire_to(target: Target) -> windows::core::Result<Wire> {
    let state = DisplayManager::Create(DisplayManagerOptions::None)?.TryReadCurrentStateForAllTargets()?.State()?;
    for view in state.Views()? {
        for path in view.Paths()? {
            let screen = path.Target()?;
            let card = screen.Adapter()?.Id()?;
            if (card.LowPart, card.HighPart, screen.AdapterRelativeId()?) == target {
                return Ok(Wire::of(path.WireFormat()?.HdrMetadata()?));
            }
        }
    }
    Ok(Wire::Unknown)
}

fn read(screen: &[u16; 32]) -> Wire {
    target_of(screen).map_or(Wire::Unknown, |target| {
        wire_to(target).unwrap_or_else(|e| {
            tracing::warn!("HDR: Windows does not describe what it sends the screen: {e}");
            Wire::Unknown
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_of_the_setting_is_a_mode_and_nothing_is_off() {
        assert_eq!([None, Some(0.0), Some(1.0), Some(2.0), Some(3.0)].map(Mode::of), [Mode::Off, Mode::Off, Mode::On, Mode::Auto, Mode::Off]);
        // (Nobody in the tests sets it.)
        assert_eq!(mode(), Mode::Off);
    }

    #[test]
    fn only_dolby_visions_own_word_is_dolby_vision() {
        use DisplayWireFormatHdrMetadata as Metadata;
        assert_eq!(Metadata::DolbyVisionLowLatency.0, 3);
        assert_eq!([0, 1, 2, 3].map(|n| Wire::of(Metadata(n))), [Wire::Other, Wire::Other, Wire::Other, Wire::DolbyVision]);
    }

    #[test]
    fn auto_engages_only_when_windows_sends_dolby_vision() {
        for wire in [Wire::Unknown, Wire::Other, Wire::DolbyVision] {
            assert!(!engages(Mode::Off, || panic!("off asks nothing")));
            assert!(engages(Mode::On, || panic!("on asks nothing")));
            assert_eq!(engages(Mode::Auto, || wire), wire == Wire::DolbyVision);
        }
    }

    #[test]
    #[ignore = "asks the Windows of this machine about its screens"]
    fn windows_says_what_it_sends_the_first_screen() {
        let mut screen = [0; 32];
        for (to, from) in screen.iter_mut().zip(r"\\.\DISPLAY1".encode_utf16()) {
            *to = from;
        }
        let target = target_of(&screen).expect("an output for the first screen");
        let wire = wire_to(target).expect("the Windows Runtime's description of the screens");
        println!("{target:?}: {wire:?}");
        assert_ne!(wire, Wire::Unknown);
    }
}
