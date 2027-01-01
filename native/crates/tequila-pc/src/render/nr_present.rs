//! A Present-stage layer reads its own copies during
//! Streamline's first DLSS-G evaluation. Its cross-queue selector looks at
//! *completed* captures on the CPU. A GPU queue Wait alone is insufficient.
//! Only wait for the engine's input list, never for work produced by Present.
use std::time::Instant;

fn requested(value: Option<&str>) -> bool {
    value == Some("1")
}

const LIMIT_MS: u32 = 50;
const MAX_TIMEOUTS: u32 = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Outcome { Ready, Waited, Timeout, Failed }

#[derive(Default)]
struct Gate {
    active: bool,
    frames: u64,
    waited: u64,
    micros: u64,
    timeouts: u32,
    consecutive: u32,
}

impl Gate {
    fn before(&mut self, selected: bool, generating: bool, check: impl FnOnce(u32) -> Outcome) {
        if !selected {
            if self.active {
                tracing::info!("NR Present sync: off (layer placement or Streamline changed)");
                *self = Self::default();
            }
            return;
        }
        if !generating || self.consecutive >= MAX_TIMEOUTS { return; }
        if !self.active {
            self.active = true;
            tracing::info!("NR Present sync: on, checking the current frame before Streamline Present, limit {LIMIT_MS} ms");
        }
        let start = Instant::now();
        let result = check(LIMIT_MS);
        self.frames += 1;
        self.micros += start.elapsed().as_micros() as u64;
        match result {
            Outcome::Ready => self.consecutive = 0,
            Outcome::Waited => {
                self.waited += 1;
                self.consecutive = 0;
            }
            Outcome::Timeout => {
                self.timeouts += 1;
                self.consecutive += 1;
            }
            Outcome::Failed => self.consecutive = MAX_TIMEOUTS,
        }
        if self.frames == 1 || self.frames % 300 == 0 || self.consecutive >= MAX_TIMEOUTS {
            tracing::info!("NR Present sync: frames={}, waited={}, timeouts={}, average={} us, last={result:?}",
                self.frames, self.waited, self.timeouts, self.micros / self.frames);
        }
        if self.consecutive >= MAX_TIMEOUTS {
            tracing::warn!("NR Present sync: stopped waiting ({result:?}); leaving the active NR and Streamline modes unchanged");
        }
    }
}

#[cfg(windows)]
mod gpu {
    use super::{Gate, Outcome};
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::sync::OnceLock;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Graphics::Direct3D12::ID3D12Fence;
    use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    #[derive(Default)]
    struct Completion {
        event: Option<OwnedHandle>,
        pending: bool,
    }

    impl Completion {
        fn check(&mut self, fence: &ID3D12Fence, target: u64, limit: u32) -> Outcome {
            // SAFETY: the window owns both the fence and its signal. Our event
            // is private, auto-reset, and kept alive across a timed-out wait.
            unsafe {
                match fence.GetCompletedValue() {
                    u64::MAX => return Outcome::Failed,
                    n if n >= target => return Outcome::Ready,
                    _ => {}
                }
                if self.event.is_none() {
                    let Ok(handle) = CreateEventW(None, false, false, None) else { return Outcome::Failed };
                    self.event = Some(OwnedHandle::from_raw_handle(handle.0));
                }
                let event = HANDLE(self.event.as_ref().unwrap().as_raw_handle());
                // A late wake-up from the previous frame must never release
                // this one. Do not register another wait on a pending event.
                if self.pending {
                    match WaitForSingleObject(event, 0) {
                        WAIT_OBJECT_0 => self.pending = false,
                        WAIT_TIMEOUT => return Outcome::Timeout,
                        _ => return Outcome::Failed,
                    }
                }
                if fence.SetEventOnCompletion(target, event).is_err() { return Outcome::Failed; }
                self.pending = true;
                match WaitForSingleObject(event, limit) {
                    WAIT_OBJECT_0 => {
                        self.pending = false;
                        let done = fence.GetCompletedValue();
                        if done >= target && done != u64::MAX { Outcome::Waited } else { Outcome::Failed }
                    }
                    WAIT_TIMEOUT => Outcome::Timeout,
                    _ => Outcome::Failed,
                }
            }
        }
    }

    #[derive(Default)]
    pub(crate) struct Sync {
        gate: Gate,
        completion: Completion,
    }

    impl Sync {
        pub(crate) fn before(&mut self, streamline: bool, generating: bool, fence: &ID3D12Fence, target: u64) {
            static ENABLED: OnceLock<bool> = OnceLock::new();
            // The host opts managed Radeon NR sessions in at launch. Layer
            // placement can still change while the game is running.
            if !*ENABLED.get_or_init(|| super::requested(std::env::var("TEQUILA_NR_PRESENT_SYNC").ok().as_deref())) {
                return;
            }
            let selected = streamline && crate::settings::nr_at_present();
            self.gate.before(selected, generating, |limit| self.completion.check(fence, target, limit));
        }
    }
}

#[cfg(windows)]
pub(super) use gpu::Sync;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synchronization_requires_the_process_flag() {
        for v in [None, Some(""), Some("auto"), Some("0")] {
            assert!(!requested(v));
        }
        assert!(requested(Some("1")));
    }

    #[test]
    fn bypass_inactive_frames_and_leave_nr_to_the_plugin() {
        let mut gate = Gate::default();
        gate.before(false, true, |_| unreachable!());
        gate.before(true, false, |_| unreachable!());
        gate.before(true, true, |_| Outcome::Ready);
        gate.before(true, true, |_| Outcome::Waited);
        assert_eq!((gate.frames, gate.waited), (2, 1));
        gate.before(false, true, |_| unreachable!());
        assert!(!gate.active);
    }

    #[test]
    fn repeated_timeouts_or_device_error_stop_the_waits() {
        let mut gate = Gate::default();
        for _ in 0..MAX_TIMEOUTS {
            gate.before(true, true, |limit| { assert_eq!(limit, 50); Outcome::Timeout });
        }
        gate.before(true, true, |_| unreachable!());
        gate.before(false, false, |_| unreachable!());
        gate.before(true, true, |_| Outcome::Failed);
        gate.before(true, true, |_| unreachable!());
    }

    #[test]
    fn late_guides_are_ready_before_the_first_interpolation() {
        let mut gate = Gate::default();
        // Synthetic replay of the capture pairs in a Present-stage run.
        for (current, done) in [(94,92), (154,152), (217,215), (277,275), (338,336), (398,397)] {
            let mut completed = done;
            gate.before(true, true, |budget| {
                assert!(completed < current && budget >= 20);
                completed = current;
                Outcome::Waited
            });
            assert_eq!(completed, current);
        }
        assert_eq!((gate.frames, gate.waited, gate.timeouts), (6,6,0));
    }
}
