//! Windows' side: the monitors that show something, and Windows' switch for HDR of each. (From LarpSandwich Native's `hustler-screens`.)
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Dxgi::Common::DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput6};
use windows::core::Interface;
use windows_sys::Win32::Devices::Display::*;
use windows_sys::Win32::Foundation::LUID;
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW, MonitorFromWindow};

use crate::{Monitors, Switch};

/// The monitors of this PC.
pub struct Windows {
    /// The screen the game's window comes up on, by Windows' short name (`\\.\DISPLAY2`); none: the main one.
    screen: Option<String>,
}

impl Windows {
    pub fn on(screen: Option<String>) -> Windows {
        Windows { screen }
    }
}

impl Monitors for Windows {
    fn games(&self) -> Option<String> {
        let screen = self.screen.clone().or_else(main_screen)?;
        targets().into_iter().find(|t| t.screen.eq_ignore_ascii_case(&screen)).map(|t| t.name)
    }

    fn switch(&self, monitor: &str) -> Option<Switch> {
        target(monitor)?.switch()
    }

    fn turn(&self, monitor: &str, on: bool) -> bool {
        target(monitor).is_some_and(|t| t.turn(on))
    }

    fn wait(&self, monitor: &str, at_most: Duration) -> bool {
        let began = Instant::now();
        loop {
            // (What counts is what the renderer will hear.)
            if target(monitor).is_some_and(|t| shown_on(&t.screen)) {
                return true;
            }
            if began.elapsed() >= at_most {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The main screen's short name.
fn main_screen() -> Option<String> {
    // SAFETY: plain questions; the answer goes into a structure that says its size. (Without a window it is the main screen.)
    unsafe {
        let monitor = MonitorFromWindow(std::ptr::null_mut(), MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        (GetMonitorInfoW(monitor, (&raw mut info).cast()) != 0).then(|| until_nought(&info.szDevice))
    }
}

/// Whether Direct3D sees that screen in HDR.
fn shown_on(screen: &str) -> bool {
    // SAFETY: plain questions about what is plugged in.
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else { return false };
        (0..).map_while(|i| factory.EnumAdapters1(i).ok()).any(|card| {
            let mut outputs = (0..).map_while(|i| card.EnumOutputs(i).ok());
            outputs.any(|output| {
                let said = output.cast::<IDXGIOutput6>().and_then(|output| output.GetDesc1());
                said.is_ok_and(|d| until_nought(&d.DeviceName).eq_ignore_ascii_case(screen) && d.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020)
            })
        })
    }
}

/// A question about a monitor or an order for it: what kind it is, and so many words.
#[repr(C)]
struct Packet<const N: usize> {
    head: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    words: [u32; N],
}

/// Those that came with Windows 11 24H2.
const GET_COLOURS_2: DISPLAYCONFIG_DEVICE_INFO_TYPE = 15;
const SET_HDR: DISPLAYCONFIG_DEVICE_INFO_TYPE = 16;

/// Where a monitor is plugged in now.
struct Target {
    adapter: LUID,
    id: u32,
    /// The screen it shows (`\\.\DISPLAY1`).
    screen: String,
    name: String,
}

impl Target {
    fn ask<const N: usize>(&self, kind: DISPLAYCONFIG_DEVICE_INFO_TYPE) -> Option<[u32; N]> {
        let mut p = Packet { head: head::<Packet<N>>(kind, self.adapter, self.id), words: [0; N] };
        // SAFETY: a question as large as it says.
        (unsafe { DisplayConfigGetDeviceInfo(&raw mut p.head) } == 0).then_some(p.words)
    }

    fn order(&self, kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, on: bool) -> bool {
        let p = Packet { head: head::<Packet<1>>(kind, self.adapter, self.id), words: [on.into()] };
        // SAFETY: an order as large as it says.
        unsafe { DisplayConfigSetDeviceInfo(&raw const p.head) == 0 }
    }

    /// How its switch for HDR stands; nothing: Windows does not say.
    fn switch(&self) -> Option<Switch> {
        self.ask(GET_COLOURS_2).map(newer).or_else(|| self.ask(DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO).map(older))
    }

    /// Turns it. Whether Windows lets us.
    fn turn(&self, on: bool) -> bool {
        self.order(SET_HDR, on) || self.order(DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE, on)
    }
}

fn head<T>(kind: DISPLAYCONFIG_DEVICE_INFO_TYPE, adapter: LUID, id: u32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: kind, size: size_of::<T>() as u32, adapterId: adapter, id }
}

fn until_nought(text: &[u16]) -> String {
    String::from_utf16_lossy(&text[..text.iter().position(|&c| c == 0).unwrap_or(text.len())])
}

/// The newer answer: what it can and what is chosen, and in which way the screen is now.
fn newer([bits, _, _, way]: [u32; 4]) -> Switch {
    const FORBIDDEN: u32 = 1 << 3;
    const CAN: u32 = 1 << 4;
    const CHOSEN: u32 = 1 << 5;
    const IN_HDR: u32 = 2;
    // (Chosen, but not so just now, as on a battery: it is the player's switch all the same.)
    Switch { can: bits & CAN != 0 && bits & FORBIDDEN == 0, on: bits & CHOSEN != 0 || way == IN_HDR }
}

/// The older one. With colour management for an ordinary screen it says "on", too, and that the wide colours are forced.
fn older([bits, ..]: [u32; 3]) -> Switch {
    const CAN: u32 = 1;
    const ON: u32 = 1 << 1;
    const MANAGED: u32 = 1 << 2;
    const FORBIDDEN: u32 = 1 << 3;
    Switch { can: bits & (CAN | MANAGED | FORBIDDEN) == CAN, on: bits & (ON | MANAGED) == ON }
}

/// The monitors that show something.
fn targets() -> Vec<Target> {
    let mut paths = Vec::new();
    // SAFETY: Windows' own calls, with room for as many as it says; names go into structures that say their size.
    unsafe {
        // (Between the two questions a monitor may come.)
        for _ in 0..3 {
            let (mut n, mut modes) = (0, 0);
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut modes) != 0 {
                break;
            }
            let mut room = vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize];
            let mut unread = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
            if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut n, room.as_mut_ptr(), &mut modes, unread.as_mut_ptr(), std::ptr::null_mut()) == 0 {
                room.truncate(n as usize);
                paths = room;
                break;
            }
        }
        let target = |p: DISPLAYCONFIG_PATH_INFO| {
            let (from, to) = (p.sourceInfo, p.targetInfo);
            let mut screen = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: head::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, from.adapterId, from.id),
                ..Default::default()
            };
            let mut monitor = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: head::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, to.adapterId, to.id),
                ..Default::default()
            };
            let known = DisplayConfigGetDeviceInfo(&raw mut screen.header) == 0 && DisplayConfigGetDeviceInfo(&raw mut monitor.header) == 0;
            let name = until_nought(&monitor.monitorDevicePath);
            (known && !name.is_empty()).then(|| Target { adapter: to.adapterId, id: to.id, screen: until_nought(&screen.viewGdiDeviceName), name })
        };
        paths.into_iter().filter_map(target).collect()
    }
}

/// The one with this name ([`Target::name`]).
fn target(name: &str) -> Option<Target> {
    targets().into_iter().find(|t| t.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_management_is_not_taken_for_hdr() {
        let is = |can, on| Switch { can, on };
        // Windows 11 24H2: neither, HDR, colour management, chosen but not so on a battery, forbidden, no HDR in it.
        let said = [[0x51, 0, 8, 0], [0x73, 0, 10, 2], [0xD3, 0, 8, 1], [0x71, 0, 8, 0], [0x59, 0, 8, 0], [0x41, 0, 8, 0]];
        assert_eq!(said.map(newer), [is(true, false), is(true, true), is(true, false), is(true, true), is(false, false), is(false, false)]);
        // Before: neither, HDR, colour management, forbidden, none.
        assert_eq!([1, 3, 7, 9, 0].map(|bits| older([bits, 0, 8])), [is(true, false), is(true, true), is(false, false), is(false, false), is(false, false)]);
    }

    #[test]
    fn a_question_is_as_large_as_windows_wants_it() {
        assert_eq!([size_of::<Packet<3>>(), size_of::<Packet<4>>(), size_of::<Packet<1>>()], [32, 36, 24]);
    }
}
