//! Dedicated D3D12 `COMPUTE` queue runner for FSR frame generation
//! (`LARP_FG_QUEUE=1` or `high` for high priority; off by default).
//!
//! Adapted from `vodka-continued` / `larpcity` `presentqueue.rs` (GPL-3.0-or-later)
//! to integrate cleanly alongside Tequila's existing swap-chain and `present_queue`
//! plumbing without altering default graphics-queue presentation.
//!
//! When opted in (`LARP_FG_QUEUE=1|high`), FSR frame generation dispatches run on
//! a dedicated `D3D12_COMMAND_LIST_TYPE_COMPUTE` command queue synchronized via
//! explicit cross-queue fences (`Wait` behind `GRAPHICS`'s input copy, then
//! `GRAPHICS` `Wait`s behind this queue before reading the generated frame).
//! Shared pictures rest in `D3D12_RESOURCE_STATE_COMMON` between queues so both
//! `DIRECT` and `COMPUTE` command lists stay state-valid under the D3D12 debug
//! layer.

use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE, D3D12_COMMAND_LIST_TYPE_COMPUTE,
    D3D12_COMMAND_QUEUE_DESC, D3D12_COMMAND_QUEUE_PRIORITY_HIGH, D3D12_FENCE_FLAG_NONE,
    ID3D12CommandAllocator, ID3D12CommandQueue, ID3D12Device, ID3D12Fence, ID3D12GraphicsCommandList,
};
use windows::core::Interface;

/// Parses `LARP_FG_QUEUE`:
/// - `Some("high")` -> `Some(true)` (high-priority `COMPUTE` queue)
/// - `Some("1" | "on" | "true" | "yes")` -> `Some(false)` (normal-priority `COMPUTE` queue)
/// - anything else / unset / `0` / `off` -> `None` (disabled, stays on `GRAPHICS`)
fn parse_mode(value: Option<&str>) -> Option<bool> {
    let trimmed = value?.trim();
    if trimmed.eq_ignore_ascii_case("high") {
        Some(true)
    } else if matches!(trimmed.to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes") {
        Some(false)
    } else {
        None
    }
}

/// Creates a dedicated `COMPUTE` queue runner for FSR frame generation when
/// `LARP_FG_QUEUE=1` or `LARP_FG_QUEUE=high` is set (off by default).
pub(crate) fn generation(device: &ID3D12Device) -> Option<Runner> {
    let high = parse_mode(std::env::var("LARP_FG_QUEUE").ok().as_deref())?;
    let made = Runner::compute(device, high);
    match &made {
        Ok(_) => tracing::info!(high, "frame generation: on a compute queue of its own (LARP_FG_QUEUE)"),
        Err(error) => tracing::warn!(%error, "frame generation: no compute queue, it stays on the graphics queue"),
    }
    made.ok()
}

/// Completion state of a bounded [`Runner`] drain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaitStatus {
    Complete,
    TimedOut,
    Removed,
}

/// `ID3D12Fence::GetCompletedValue` returns `u64::MAX` when the device is removed.
#[inline]
fn completed_value(raw: u64) -> Option<u64> {
    (raw != u64::MAX).then_some(raw)
}

#[inline]
fn poll_wait(sent: u64, raw: u64) -> Option<WaitStatus> {
    match completed_value(raw) {
        None => Some(WaitStatus::Removed),
        Some(done) if done >= sent => Some(WaitStatus::Complete),
        Some(_) => None,
    }
}

fn wait_poll_until(
    sent: u64,
    until: Instant,
    mut now: impl FnMut() -> Instant,
    mut observe: impl FnMut() -> u64,
    mut sleep: impl FnMut(Duration),
) -> WaitStatus {
    loop {
        if let Some(status) = poll_wait(sent, observe()) {
            return status;
        }
        if now() >= until {
            return WaitStatus::TimedOut;
        }
        sleep(Duration::from_micros(200));
    }
}

/// A fence point signalled behind a submission on [`Runner`].
#[derive(Clone)]
pub(crate) struct Ready {
    pub(crate) fence: ID3D12Fence,
    pub(crate) value: u64,
}

struct Recorded {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

/// Command lists and fence tracking for a dedicated queue (`COMPUTE` for
/// `LARP_FG_QUEUE`, or `DIRECT` in hardware comparison tests).
pub(crate) struct Runner {
    kind: D3D12_COMMAND_LIST_TYPE,
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    sent: u64,
    lists: Vec<Recorded>,
    /// Objects retained until the fence passes their submission value.
    holds: Vec<(u64, Box<dyn std::any::Any + Send>)>,
}

impl Runner {
    #[cfg(test)]
    pub(crate) fn new(device: &ID3D12Device, queue: &ID3D12CommandQueue) -> windows::core::Result<Runner> {
        Self::with_kind(
            device,
            queue,
            windows::Win32::Graphics::Direct3D12::D3D12_COMMAND_LIST_TYPE_DIRECT,
        )
    }

    fn with_kind(
        device: &ID3D12Device,
        queue: &ID3D12CommandQueue,
        kind: D3D12_COMMAND_LIST_TYPE,
    ) -> windows::core::Result<Runner> {
        // SAFETY: plain object creation.
        let fence = unsafe { device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }?;
        Ok(Runner { kind, queue: queue.clone(), fence, sent: 0, lists: Vec::new(), holds: Vec::new() })
    }

    /// Creates a runner owning a dedicated D3D12 `COMPUTE` command queue.
    pub(crate) fn compute(device: &ID3D12Device, high: bool) -> windows::core::Result<Runner> {
        let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
        let priority = if high { D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0 } else { 0 };
        // SAFETY: plain object creation.
        let queue = unsafe {
            device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC {
                Type: kind,
                Priority: priority,
                ..Default::default()
            })
        }?;
        Self::with_kind(device, &queue, kind)
    }

    /// Returns the fence point behind the most recently submitted list.
    pub(crate) fn ready(&self) -> Ready {
        Ready { fence: self.fence.clone(), value: self.sent }
    }

    pub(crate) fn observe(&self) -> u64 {
        // SAFETY: live fence owned by this runner.
        unsafe { self.fence.GetCompletedValue() }
    }

    pub(crate) fn sent(&self) -> u64 {
        self.sent
    }

    /// Releases objects from completed lists and reports device removal
    /// explicitly (`GetCompletedValue() == u64::MAX` is never treated as done).
    pub(crate) fn reap(&mut self) -> WaitStatus {
        let Some(finished) = completed_value(self.observe()) else {
            return WaitStatus::Removed;
        };
        self.holds.retain(|(value, _)| *value > finished);
        if finished >= self.sent { WaitStatus::Complete } else { WaitStatus::TimedOut }
    }

    /// Retains `thing` until the most recently submitted list completes.
    pub(crate) fn hold(&mut self, thing: Box<dyn std::any::Any + Send>) {
        self.holds.push((self.sent, thing));
    }

    /// Orders subsequent work on this queue behind `value` of another queue's `fence`.
    pub(crate) fn behind(&self, fence: &ID3D12Fence, value: u64) -> bool {
        // SAFETY: our queue and a live fence.
        match unsafe { self.queue.Wait(fence, value) } {
            Ok(()) => true,
            Err(error) => {
                tracing::warn!(%error, "fg compute queue: could not wait for another queue");
                false
            }
        }
    }

    /// Records into an idle (or new) command list, executes it, and signals our fence.
    pub(crate) fn run(&mut self, device: &ID3D12Device, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> bool {
        let Some(finished) = completed_value(self.observe()) else {
            tracing::warn!("fg compute queue: device removed, refusing to reuse command lists");
            return false;
        };
        self.holds.retain(|(value, _)| *value > finished);
        let index = match self.lists.iter().position(|l| l.sent <= finished) {
            Some(index) => index,
            None => {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<Recorded> {
                        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(self.kind)?;
                        let list: ID3D12GraphicsCommandList =
                            device.CreateCommandList(0, self.kind, &allocator, None)?;
                        list.Close()?;
                        Ok(Recorded { allocator, list, sent: 0 })
                    })()
                };
                match made {
                    Ok(list) => self.lists.push(list),
                    Err(error) => {
                        tracing::warn!(%error, "fg compute queue: could not allocate command list");
                        return false;
                    }
                }
                self.lists.len() - 1
            }
        };
        let own = &mut self.lists[index];
        // SAFETY: the list's prior run completed; closed before execution on our queue.
        let ran = unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()?;
                crate::residency::execute(&self.queue, &[Some(own.list.cast()?)]);
                Ok(())
            })()
        };
        if let Err(error) = ran {
            tracing::warn!(%error, "fg compute queue: list did not record");
            return false;
        }
        // SAFETY: our queue and fence. Submitted lists must stay tracked.
        if let Err(error) = unsafe { self.queue.Signal(&self.fence, self.sent + 1) } {
            crate::host::fail(format_args!("fg compute queue: submitted list could not be tracked ({error})"));
        }
        self.sent += 1;
        own.sent = self.sent;
        true
    }

    /// Waits until all submitted lists complete, bounded by `until`.
    pub(crate) fn wait_until(&mut self, until: Instant) -> WaitStatus {
        let sent = self.sent;
        let status = wait_poll_until(sent, until, Instant::now, || self.observe(), std::thread::sleep);
        if status != WaitStatus::Removed {
            let _ = self.reap();
        }
        status
    }

    /// Waits up to 2 s for all submitted lists to complete.
    #[cfg(test)]
    pub(crate) fn wait(&mut self) -> WaitStatus {
        self.wait_until(Instant::now() + Duration::from_secs(2))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_parser_defaults_off_and_supports_normal_and_high_priority() {
        assert_eq!(parse_mode(None), None);
        for off in ["", "0", "off", "false", "no", "auto"] {
            assert_eq!(parse_mode(Some(off)), None, "{off:?}");
        }
        for normal in ["1", " 1 ", "on", "TRUE", "yes"] {
            assert_eq!(parse_mode(Some(normal)), Some(false), "{normal:?}");
        }
        for high in ["high", " HIGH "] {
            assert_eq!(parse_mode(Some(high)), Some(true), "{high:?}");
        }
    }

    #[test]
    fn device_removed_sentinel_is_never_treated_as_complete() {
        assert_eq!(completed_value(u64::MAX), None);
        assert_eq!(completed_value(0), Some(0));
        assert_eq!(poll_wait(0, u64::MAX), Some(WaitStatus::Removed));
        assert_eq!(poll_wait(5, u64::MAX), Some(WaitStatus::Removed));
        assert_eq!(poll_wait(5, 4), None);
        assert_eq!(poll_wait(5, 5), Some(WaitStatus::Complete));
    }

    #[test]
    fn wait_poll_until_distinguishes_complete_timeout_and_removed() {
        use std::cell::Cell;
        let base = Instant::now();
        let until = base + Duration::from_secs(2);

        let t = Cell::new(base);
        let mut values = [3u64, 5].into_iter();
        let status = wait_poll_until(
            5,
            until,
            || t.get(),
            || values.next().unwrap_or(5),
            |d| t.set(t.get() + d),
        );
        assert_eq!(status, WaitStatus::Complete);

        let mut sleeps = 0usize;
        let status = wait_poll_until(5, until, || base, || u64::MAX, |_| sleeps += 1);
        assert_eq!(status, WaitStatus::Removed);
        assert_eq!(sleeps, 0);

        let t = Cell::new(base);
        let status = wait_poll_until(5, until, || t.get(), || 4, |_| t.set(until));
        assert_eq!(status, WaitStatus::TimedOut);
    }
}
