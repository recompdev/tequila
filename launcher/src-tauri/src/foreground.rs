//! Window focus for the launcher and the game it starts.

#[cfg(windows)]
use windows::Win32::{
    Foundation::{HWND, LPARAM},
    UI::WindowsAndMessaging::{
        EnumWindows, GWL_EXSTYLE, GW_OWNER, GetClassNameW, GetForegroundWindow, GetWindow,
        GetWindowLongW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow,
        WS_EX_TOOLWINDOW,
    },
};

#[cfg(windows)]
use windows::core::BOOL;

#[cfg(windows)]
fn owner(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: the PID is written into a valid local variable.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

#[cfg(windows)]
pub fn is_ours() -> bool {
    owner(unsafe { GetForegroundWindow() }) == std::process::id()
}

/// Finds the game's visible top-level window and asks Windows to bring it forward.
#[cfg(windows)]
pub fn show_game(pid: u32) -> bool {
    struct Search {
        pid: u32,
        found: Option<HWND>,
    }

    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        // SAFETY: EnumWindows runs this callback synchronously with a pointer to Search.
        let search = unsafe { &mut *(data.0 as *mut Search) };
        if owner(window) != search.pid {
            return true.into();
        }
        // SAFETY: these are queries on the window passed to us and a local buffer.
        unsafe {
            if !IsWindowVisible(window).as_bool()
                || IsIconic(window).as_bool()
                || GetWindow(window, GW_OWNER).is_ok()
                || GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
            {
                return true.into();
            }
            let mut class = [0; 256];
            let length = GetClassNameW(window, &mut class) as usize;
            if length == 0 || class[..length].iter().copied().eq("tequila-waiting".encode_utf16()) {
                return true.into();
            }
        }
        search.found = Some(window);
        false.into()
    }

    let mut search = Search { pid, found: None };
    // SAFETY: the stack variable stays live through the synchronous enumeration.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut search as *mut Search as isize)) };
    let Some(window) = search.found else { return false };
    // SAFETY: both calls take window handles; Windows can decline the focus request.
    unsafe {
        if GetForegroundWindow() != window {
            let _ = SetForegroundWindow(window);
        }
    }
    true
}

#[cfg(not(windows))]
pub fn is_ours() -> bool {
    true
}

#[cfg(not(windows))]
pub fn show_game(_pid: u32) -> bool {
    false
}
