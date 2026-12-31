//! NVIDIA's profile for this program is read beside the making of the device, not before it.
//!
//! [`super::driver_profile`] looks at every start whether the driver has enough room for the game's programs. For that the driver reads its whole
//! database of profiles (`NvAPI_DRS_LoadSettings`: 160 to 300 ms on an RTX 4080 with driver 621.14), and the start waited for it. Making the device takes
//! longer than that and needs nothing of the answer, so both go side by side.
//!
//! Only an administrator may write into a profile. A start with those rights goes one after the other as ever: what it writes is there before the device.
//! Without them the driver refuses every change (-137), whenever it is asked, and the order says nothing.
//!
//! The setting is read on a thread of its own in EngineHook too (`card_probe.rs`, `card_probe/shader_heap.rs`, GPL-3.0-or-later).
//! `LARP_PC_DRIVER_CACHE_EH=0`: always one after the other.
use std::sync::{Mutex, PoisonError};
use std::thread::{Builder, JoinHandle};
use std::time::Instant;

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

static PROFILE: Beside = Beside::new();

/// Work that goes on beside the start, one at a time.
struct Beside(Mutex<Option<JoinHandle<()>>>);

impl Beside {
    const fn new() -> Beside {
        Beside(Mutex::new(None))
    }

    /// Does `work`: on a thread of its own if it may be `apart`, else before this comes back.
    fn begin(&self, apart: bool, work: impl FnOnce() + Clone + Send + 'static) {
        // (A second card of NVIDIA's asks again when the first one cannot do all it takes.)
        self.settled();
        if apart && let Ok(thread) = Builder::new().name("nvidia-profile".into()).spawn(work.clone()) {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(thread);
            return;
        }
        work();
    }

    /// Waits for it. Whether there was any.
    fn settled(&self) -> bool {
        let Some(thread) = self.0.lock().unwrap_or_else(PoisonError::into_inner).take() else { return false };
        if thread.join().is_err() {
            tracing::warn!("PC renderer: looking at NVIDIA's profile for this program failed");
        }
        true
    }
}

/// Whether the answer may come after the device is begun.
fn apart(wanted: bool, administrator: bool) -> bool {
    wanted && !administrator
}

/// Whether this process has an administrator's rights. (Where Windows does not say: as if it had.)
fn administrator() -> bool {
    let mut has = TOKEN_ELEVATION { TokenIsElevated: 1 };
    let (mut token, mut len) = (std::ptr::null_mut(), 0);
    // SAFETY: a question about this process, with room for the answer; the handle is closed behind it.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0 {
            if GetTokenInformation(token, TokenElevation, (&raw mut has).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut len) == 0 {
                has.TokenIsElevated = 1;
            }
            CloseHandle(token);
        }
    }
    has.TokenIsElevated != 0
}

/// Has `work` look at the profile, beside the device that is made next where it may.
pub(super) fn begin(work: impl FnOnce() + Clone + Send + 'static) {
    PROFILE.begin(apart(super::dlss_inputs::says("LARP_PC_DRIVER_CACHE_EH"), administrator()), work);
}

/// The device is made: what comes next reads NVIDIA's profiles itself (Streamline, DLSS), and [`super::startup_profiles`] has to be there before it.
pub(super) fn settled() {
    let began = Instant::now();
    if PROFILE.settled() {
        tracing::info!(waited_ms = began.elapsed().as_millis() as u64, "loading: NVIDIA's profile was read beside the device");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::mpsc::{Receiver, channel};
    use std::thread::{ThreadId, current};

    /// Work that says which thread it is on, once it may.
    fn work(go: Option<Receiver<()>>) -> (impl FnOnce() + Clone + Send + 'static, Receiver<ThreadId>) {
        let (tell, told) = channel();
        let go = Arc::new(Mutex::new(go));
        let work = move || {
            if let Some(go) = &*go.lock().unwrap() {
                go.recv().unwrap();
            }
            tell.send(current().id()).unwrap();
        };
        (work, told)
    }

    #[test]
    fn only_a_start_that_cannot_write_goes_on_without_the_answer() {
        assert!(apart(true, false));
        for (wanted, administrator) in [(true, true), (false, false), (false, true)] {
            assert!(!apart(wanted, administrator), "wanted {wanted}, administrator {administrator}");
        }
    }

    #[test]
    fn the_start_goes_on_beside_it_and_waits_at_the_end() {
        let beside = Beside::new();
        let (go, wait) = channel();
        let (work, told) = work(Some(wait));
        beside.begin(true, work);
        // It cannot be through before it is let go, and `begin` came back all the same.
        assert!(told.try_recv().is_err());
        go.send(()).unwrap();
        assert!(beside.settled());
        assert_ne!(told.try_recv().expect("waited for"), current().id());
        assert!(!beside.settled(), "once");
    }

    #[test]
    fn one_after_the_other_it_is_done_on_the_thread_that_asks() {
        let beside = Beside::new();
        let (work, told) = work(None);
        beside.begin(false, work);
        assert_eq!(told.try_recv().expect("done already"), current().id());
        assert!(!beside.settled(), "nothing to wait for");
    }

    #[test]
    fn a_second_card_asks_after_the_first_ones_answer() {
        let beside = Beside::new();
        let said = Arc::new(Mutex::new(Vec::new()));
        for n in 0..3 {
            let said = said.clone();
            beside.begin(n < 2, move || {
                std::thread::sleep(std::time::Duration::from_millis(20 * (2 - n)));
                said.lock().unwrap().push(n);
            });
        }
        assert_eq!(*said.lock().unwrap(), [0, 1, 2]);
    }

    #[test]
    fn a_failure_of_its_own_does_not_end_the_start() {
        let beside = Beside::new();
        beside.begin(true, || panic!("the driver's library"));
        assert!(beside.settled() && !beside.settled());
        let (work, told) = work(None);
        beside.begin(true, work);
        assert!(beside.settled() && told.try_recv().is_ok());
    }

    #[test]
    fn windows_says_whether_this_is_an_administrator() {
        // SAFETY: a plain question.
        assert_eq!(administrator(), unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } != 0);
    }

    /// Streamline and DLSS open the profiles as soon as the renderer has its device.
    #[test]
    fn the_device_is_not_handed_on_before_the_answer() {
        let source = include_str!("mod.rs");
        let from = source.find("pub fn card()").unwrap();
        let body = &source[from..from + source[from..].find("\n}").unwrap()];
        assert!(body.find("card::make()").unwrap() < body.find("driver_cache_eh::settled()").unwrap());
    }
}
