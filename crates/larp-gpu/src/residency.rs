//! Asynchronous paging for committed, read-only textures, and WDDM
//! residency priorities for the host's heaps and committed buffers.
//! Paging adapted from iPixzl/larp, a0267cf. Bounded paging waits,
//! `DENY_OVERBUDGET` admission and the four-tier priorities adapted from
//! larp-more-better v0.6.1 (`residency.rs`, GPL-3.0-or-later).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_NOINTERFACE, E_NOTIMPL, ERROR_TIMEOUT, HANDLE, WAIT_FAILED};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::Interface;

/// Midpoint between `D3D12_RESIDENCY_PRIORITY_NORMAL` (`0x7800_0000`) and
/// `D3D12_RESIDENCY_PRIORITY_HIGH` (`0xA001_0000`).
const PRIORITY_ELEVATED: D3D12_RESIDENCY_PRIORITY = D3D12_RESIDENCY_PRIORITY(0x9000_0000_u32 as i32);

/// WDDM residency tier of a committed resource or an `ID3D12Heap`, within
/// D3D12's guaranteed range (`LOW`..=`HIGH`; `MAXIMUM` is not guaranteed).
/// Under memory pressure the video memory manager trims the lower tiers
/// first, so frame targets and card-local heaps outlive staging buffers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Priority {
    /// Render targets, depth, frame generation surfaces and card-local
    /// buffer heaps (`D3D12_RESIDENCY_PRIORITY_HIGH`).
    Critical,
    /// Shader-writable card buffers and CPU-visible card memory.
    Elevated,
    /// WDDM's default (`D3D12_RESIDENCY_PRIORITY_NORMAL`): streamed textures.
    #[allow(dead_code)]
    Normal,
    /// Upload, read-back and shared staging (`D3D12_RESIDENCY_PRIORITY_LOW`).
    Low,
}

impl Priority {
    pub(crate) const fn raw(self) -> D3D12_RESIDENCY_PRIORITY {
        match self {
            Self::Critical => D3D12_RESIDENCY_PRIORITY_HIGH,
            Self::Elevated => PRIORITY_ELEVATED,
            Self::Normal => D3D12_RESIDENCY_PRIORITY_NORMAL,
            Self::Low => D3D12_RESIDENCY_PRIORITY_LOW,
        }
    }

    const fn bucket(self) -> usize {
        self as usize
    }
}

/// Priorities set by tier (`[Critical, Elevated, Normal, Low]`), then failures.
static PRIORITY_COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
/// Cleared once the runtime reports `SetResidencyPriority` unsupported.
static PRIORITY_SUPPORTED: AtomicBool = AtomicBool::new(true);

fn flag_on(value: Option<&str>) -> bool {
    value.map(str::trim).is_none_or(|v| {
        !["0", "off", "false", "no"].iter().any(|off| v.eq_ignore_ascii_case(off))
    })
}

/// `LARP_RESIDENCY_PRIORITY` (default on; `0`/`off`/`false`/`no` turns it off).
pub(crate) fn priorities_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| flag_on(std::env::var("LARP_RESIDENCY_PRIORITY").ok().as_deref()))
}

/// Sets the residency priority of a **committed** resource (never a placed
/// one: its heap's priority covers it, [`set_heap`]).
pub(crate) fn set_resource(device: &ID3D12Device, resource: &ID3D12Resource, priority: Priority) {
    if priorities_on() && PRIORITY_SUPPORTED.load(Ordering::Relaxed)
        && let Ok(pageable) = resource.cast::<ID3D12Pageable>()
    {
        set_pageable(device, pageable, priority);
    }
}

/// Sets the residency priority of `heap` and so of everything placed in it.
pub(crate) fn set_heap(device: &ID3D12Device, heap: &ID3D12Heap, priority: Priority) {
    if priorities_on() && PRIORITY_SUPPORTED.load(Ordering::Relaxed)
        && let Ok(pageable) = heap.cast::<ID3D12Pageable>()
    {
        set_pageable(device, pageable, priority);
    }
}

fn set_pageable(device: &ID3D12Device, pageable: ID3D12Pageable, priority: Priority) {
    let Ok(device1) = device.cast::<ID3D12Device1>() else {
        if PRIORITY_SUPPORTED.swap(false, Ordering::Relaxed) {
            tracing::info!("residency: ID3D12Device1 unavailable; default residency priorities kept");
        }
        return;
    };
    let objects = [Some(pageable)];
    let priorities = [priority.raw()];
    // SAFETY: two one-element arrays, the pageable live.
    match unsafe { device1.SetResidencyPriority(1, objects.as_ptr(), priorities.as_ptr()) } {
        Ok(()) => {
            PRIORITY_COUNTS[priority.bucket()].fetch_add(1, Ordering::Relaxed);
        }
        Err(e) if e.code() == E_NOTIMPL || e.code() == E_NOINTERFACE => {
            if PRIORITY_SUPPORTED.swap(false, Ordering::Relaxed) {
                tracing::info!(error = %e, "residency: SetResidencyPriority unsupported; default priorities kept");
            }
        }
        Err(e) => {
            PRIORITY_COUNTS[4].fetch_add(1, Ordering::Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::debug!(error = %e, ?priority, "residency: SetResidencyPriority failed (said once)");
            }
        }
    }
}

/// Priorities set by tier (`[Critical, Elevated, Normal, Low]`) and failures.
#[allow(dead_code)]
pub(crate) fn priority_counts() -> [u64; 5] {
    PRIORITY_COUNTS.each_ref().map(|c| c.load(Ordering::Relaxed))
}

/// How long a view of a title slot waits on the CPU for its texture's
/// paging before the slot is left unmade and retried
/// (`crate::descriptor::host::retry_paging_slots`).
const SETTLE_WAIT: Duration = Duration::from_millis(50);
/// How long a submission, or a view no sent list can read, waits.
const GATE_WAIT: Duration = Duration::from_secs(2);
/// Poll step where no event can be registered.
const PAGING_FALLBACK_POLL: Duration = Duration::from_millis(1);

/// Set when a paging fence timed out: title slot views stop waiting at all
/// and no texture is paged asynchronously until the paging queue drains.
static PAGING_BACKOFF: AtomicBool = AtomicBool::new(false);

/// The card's room under its target as of the last look, `u64::MAX` for
/// none known ([`note_room`]). Lock-free: [`enqueue`] runs on title threads.
static ROOM: AtomicU64 = AtomicU64::new(u64::MAX);

thread_local! {
    // An auto-reset event per waiting thread, kept open for late signals.
    // SAFETY: an unnamed event.
    static PAGING_EVENT: Option<HANDLE> = unsafe { CreateEventW(None, false, false, None) }.ok();
}

/// The card's room under its target (`crate::cardmem::Figures::target`);
/// `None`: no figures, or a budget of 0, which gives no limit.
fn room_of(figures: Option<crate::cardmem::Figures>) -> Option<u64> {
    figures.filter(|f| f.budget != 0).map(|f| f.target().saturating_sub(f.used))
}

/// Notes the card's room for [`enqueue`]'s admission (once a submission).
pub(crate) fn note_room(figures: Option<crate::cardmem::Figures>) {
    ROOM.store(room_of(figures).unwrap_or(u64::MAX), Ordering::Relaxed);
}

fn room() -> Option<u64> {
    Some(ROOM.load(Ordering::Relaxed)).filter(|&r| r != u64::MAX)
}

fn may_page_async(room: Option<u64>, backing_off: bool) -> bool {
    !backing_off && room != Some(0)
}

fn admits_async_paging() -> bool {
    may_page_async(room(), PAGING_BACKOFF.load(Ordering::Acquire))
}

// Committed read-only textures can be created before paging completes.
// Submitted lists wait on the GPU. A descriptor rewritten in place may
// already be visible to an earlier list, so its writer waits on the CPU.
// Placed resources stay under their heap's existing residency policy.

struct PagingFence {
    fence: ID3D12Fence,
    value: u64,
}

/// Keep the resource alive until its fence signals. Record a wait only
/// once per queue, even across concurrent command list submissions.
#[must_use = "publish before exposing the texture to a list, slot or upload"]
pub(crate) struct Pending {
    resource: ID3D12Resource,
    fence: ID3D12Fence,
    value: u64,
    waited: Vec<usize>,
}

struct Paging {
    /// Fences whose last signal came, for the next enqueue (one fence per
    /// enqueue in flight: the paging queue need not signal them in order).
    free: Vec<PagingFence>,
    pending: Vec<Pending>,
}

// VODKA owns one device for the lifetime of the process.
static DEVICE: OnceLock<Option<ID3D12Device3>> = OnceLock::new();
static PAGING: Mutex<Paging> = Mutex::new(Paging {
    free: Vec::new(),
    pending: Vec::new(),
});

/// Entries in [`Paging::pending`]: 0 lets [`gate`] and [`settle`] go by
/// without the lock.
static PENDING: AtomicU64 = AtomicU64::new(0);

/// Textures made resident asynchronously, enqueues refused, CPU waits in
/// [`settle`], queue waits put by [`gate`].
static ASYNC_COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

fn paging() -> std::sync::MutexGuard<'static, Paging> {
    PAGING.lock().unwrap_or_else(|e| e.into_inner())
}

/// A resource created with CREATE_NOT_RESIDENT must be enqueued before
/// publication. Older drivers keep the resident creation path.
pub(crate) fn texture_heap_flag(device: &ID3D12Device) -> D3D12_HEAP_FLAGS {
    if !admits_async_paging() {
        return D3D12_HEAP_FLAG_NONE;
    }
    let paging = DEVICE.get_or_init(|| {
        if !crate::perf_flags::async_resident() {
            return None;
        }
        device
            .cast::<ID3D12Device3>()
            .map_err(|err| {
                tracing::info!(%err, "ID3D12Device3 unavailable, using synchronous texture residency");
            })
            .ok()
    });
    if paging.is_some() {
        D3D12_HEAP_FLAG_CREATE_NOT_RESIDENT
    } else {
        D3D12_HEAP_FLAG_NONE
    }
}

/// Hands `resource`, created not resident ([`texture_heap_flag`]), to the
/// paging queue. Keep the fence private during initialization. Until
/// publication no list can name this resource and no queue needs to wait.
/// On refusal the caller falls back to a resident creation.
pub(crate) fn enqueue(device: &ID3D12Device, resource: &ID3D12Resource) -> Option<Pending> {
    if !admits_async_paging() {
        ASYNC_COUNTS[1].fetch_add(1, Ordering::Relaxed);
        return None;
    }
    let Ok(pageable) = resource.cast::<ID3D12Pageable>() else {
        return None;
    };
    let Some(Some(paging_device)) = DEVICE.get() else {
        return None;
    };
    // Creation and enqueue can enter the driver. Keep them out of the lock
    // used by queue submission. The caller has yet to publish the texture.
    let free = paging().free.pop();
    let f = match free {
        Some(f) => f,
        // SAFETY: a plain creation.
        None => match unsafe { device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) } {
            Ok(fence) => PagingFence { fence, value: 0 },
            Err(_) => {
                ASYNC_COUNTS[1].fetch_add(1, Ordering::Relaxed);
                return None;
            }
        },
    };
    let value = f.value + 1;
    // SAFETY: a live pageable of the device and a fence of ours, used by
    // this enqueue alone; the paging queue signals `value` once it is resident.
    // Over the budget the runtime refuses at once instead of evicting the
    // frame's targets; the caller then creates the texture resident.
    let asked = unsafe {
        paging_device.EnqueueMakeResident(D3D12_RESIDENCY_FLAG_DENY_OVERBUDGET, &[Some(pageable)], &f.fence, value)
    };
    if let Err(e) = asked {
        paging().free.push(f);
        ASYNC_COUNTS[1].fetch_add(1, Ordering::Relaxed);
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!(error = %e, "residency: EnqueueMakeResident refused; that texture made resident at its creation (said once)");
        }
        return None;
    }
    ASYNC_COUNTS[0].fetch_add(1, Ordering::Relaxed);
    Some(Pending { resource: resource.clone(), fence: f.fence, value, waited: Vec::new() })
}

impl Pending {
    /// Membership in the gate is the publication marker. Every committed
    /// texture joins before its first possible use. Hosted::make_early uses
    /// texheap (resident heaps), so it never adds speculative waits here.
    pub(crate) fn publish(self) {
        let mut p = paging();
        p.pending.push(self);
        PENDING.store(p.pending.len() as u64, Ordering::Release);
    }
}

/// Takes the entries whose fence came out of the table, their fences back
/// for the next enqueues.
fn prune(p: &mut Paging, retired: &mut Vec<ID3D12Resource>) {
    let mut i = 0;
    while i < p.pending.len() {
        // SAFETY: a plain query (`u64::MAX` once the device is removed).
        if unsafe { p.pending[i].fence.GetCompletedValue() } >= p.pending[i].value {
            let done = p.pending.swap_remove(i);
            retired.push(done.resource);
            p.free.push(PagingFence {
                fence: done.fence,
                value: done.value,
            });
        } else {
            i += 1;
        }
    }
    if p.pending.is_empty() {
        PAGING_BACKOFF.store(false, Ordering::Release);
    }
    PENDING.store(p.pending.len() as u64, Ordering::Release);
}

/// Submit a host command list batch behind pending texture paging work.
///
/// # Safety
/// The lists must be closed, valid for this queue, and their resources
/// kept alive until the GPU completes the batch.
pub(crate) unsafe fn execute(queue: &ID3D12CommandQueue, lists: &[Option<ID3D12CommandList>]) {
    gate(queue, Some(crate::queues::GRAPHICS));
    // SAFETY: the caller meets ExecuteCommandLists' requirements.
    unsafe { queue.ExecuteCommandLists(lists) };
}

/// # Safety
/// Closed copy-queue lists containing buffer copies only. No resource
/// paged by this module may appear, even indirectly. Tile waits still apply.
pub(crate) unsafe fn execute_ungated(queue: &ID3D12CommandQueue, lists: &[Option<ID3D12CommandList>]) {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| crate::optimization("LARP_BUFFER_COPY_UNGATED")) {
        gate(queue, None);
    }
    // SAFETY: the caller supplies live buffers and closed copy lists.
    unsafe { queue.ExecuteCommandLists(lists) };
}

fn wait_once<E>(waited: &mut Vec<usize>, key: usize, wait: impl FnOnce() -> Result<(), E>) -> Result<bool, E> {
    if waited.contains(&key) {
        return Ok(false);
    }
    wait()?;
    waited.push(key);
    Ok(true)
}

#[test]
fn host_paging_waits_once_per_queue_and_retries_failures() {
    let mut queues = Vec::new();
    assert_eq!(wait_once(&mut queues, 7, || Err(())), Err(()));
    assert_eq!(wait_once(&mut queues, 7, || Ok::<_, ()>(())), Ok(true));
    assert_eq!(wait_once::<()>(&mut queues, 7, || unreachable!()), Ok(false));
    assert_eq!(wait_once(&mut queues, 8, || Ok::<_, ()>(())), Ok(true));
}

/// Call before cardzones takes the submission's wait snapshot. None is
/// the copy queue, which has no slot in the two host queue counters.
pub(crate) fn gate(queue: &ID3D12CommandQueue, index: Option<usize>) {
    if PENDING.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut retired = Vec::new(); // Release COM references outside the paging lock.
    let key = queue.as_raw() as usize;
    let mut p = paging();
    prune(&mut p, &mut retired);
    let mut fallback = Vec::new();
    for e in &mut p.pending {
        // SAFETY: our queue and a fence of ours.
        match wait_once(&mut e.waited, key, || unsafe { queue.Wait(&e.fence, e.value) }) {
            Ok(false) => continue,
            Ok(true) => {
                if let Some(index) = index {
                    crate::cardzones::behind(index, crate::cardzones::WAIT_OTHER);
                }
                ASYNC_COUNTS[3].fetch_add(1, Ordering::Relaxed);
            }
            Err(err) => {
                // Never submit a reference to memory that is still being paged in.
                fallback.push((e.fence.clone(), e.value));
                static SAID: AtomicBool = AtomicBool::new(false);
                if !SAID.swap(true, Ordering::Relaxed) {
                    tracing::warn!(error = %err, "residency: a queue could not be told to wait for a texture's residency (said once)");
                }
            }
        }
    }
    drop(p);
    if fallback.is_empty() {
        return;
    }
    let deadline = Instant::now() + GATE_WAIT;
    for (fence, value) in fallback {
        if let Err(err) = wait_for(&fence, value, deadline) {
            // Bounded: a paging queue stalled past the deadline no longer
            // holds the submitting thread. Only a failed `queue.Wait` gets
            // here, which in practice is a lost device.
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::warn!(error = %err, "residency: a texture's paging did not finish within the submission's wait (said once)");
            }
        }
    }
}

/// A texture's paging fence, kept by a title slot left unmade until it
/// signals (`crate::descriptor::host` `PAGING_SLOTS`).
#[derive(Clone)]
pub(crate) struct PublicationFence {
    fence: ID3D12Fence,
    value: u64,
}

// SAFETY: D3D12 fences are free-threaded.
unsafe impl Send for PublicationFence {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Publication {
    Ready,
    Waiting,
    /// The device is gone (`GetCompletedValue` gives `u64::MAX`).
    Lost,
}

fn publication(completed: u64, value: u64) -> Publication {
    match completed {
        u64::MAX => Publication::Lost,
        done if done >= value => Publication::Ready,
        _ => Publication::Waiting,
    }
}

impl PublicationFence {
    pub(crate) fn status(&self) -> Publication {
        // SAFETY: a plain query of a live fence.
        publication(unsafe { self.fence.GetCompletedValue() }, self.value)
    }
}

/// Before a view of `resource` is written where a list may read it: waits
/// (on this thread, bounded) until the resource is resident, if its
/// residency is still pending. `title_slot`: a title's slot, which lists
/// already sent may read: the wait is [`SETTLE_WAIT`] (none at all while
/// paging backs off) and `Err(Some(fence))` says the caller must leave the
/// slot unmade and make it once the fence signals. Any other view waits up
/// to [`GATE_WAIT`]; the lists that read it go behind the paging fence
/// anyway ([`gate`]). `Err(None)`: the device is lost.
pub(crate) fn settle(resource: &ID3D12Resource, title_slot: bool) -> Result<(), Option<PublicationFence>> {
    if PENDING.load(Ordering::Acquire) == 0 {
        return Ok(());
    }
    settle_pending(resource, title_slot)
}

#[inline(never)]
fn settle_pending(resource: &ID3D12Resource, title_slot: bool) -> Result<(), Option<PublicationFence>> {
    let mut retired = Vec::new(); // Released after the paging lock.
    let key = resource.as_raw() as usize;
    let wait = {
        let mut p = paging();
        prune(&mut p, &mut retired);
        p.pending
            .iter()
            .find(|e| e.resource.as_raw() as usize == key)
            .map(|e| PublicationFence { fence: e.fence.clone(), value: e.value })
    };
    drop(retired);
    let Some(wait) = wait else { return Ok(()) };
    match wait.status() {
        Publication::Ready => return Ok(()),
        Publication::Lost => return Err(None),
        Publication::Waiting => {}
    }
    if title_slot && PAGING_BACKOFF.load(Ordering::Acquire) {
        return Err(Some(wait));
    }
    ASYNC_COUNTS[2].fetch_add(1, Ordering::Relaxed);
    let _zone = larp_tracy::zone!("residency: a view waits for its texture");
    let deadline = Instant::now() + if title_slot { SETTLE_WAIT } else { GATE_WAIT };
    match wait_for(&wait.fence, wait.value, deadline) {
        Ok(()) => Ok(()),
        Err(_) if wait.status() == Publication::Lost => Err(None),
        Err(_) => Err(Some(wait)),
    }
}

/// Waits until `fence` reaches `value` or `deadline` passes. A timeout
/// backs paging off until the paging queue drains.
fn wait_for(fence: &ID3D12Fence, value: u64, deadline: Instant) -> windows::core::Result<()> {
    let result = wait_until(
        value,
        deadline,
        // SAFETY: a plain query of a live fence.
        || unsafe { fence.GetCompletedValue() },
        // SAFETY: a live fence; the event stays open after a timeout.
        |event| unsafe { fence.SetEventOnCompletion(value, event) },
    );
    if let Err(error) = &result
        && error.code() == ERROR_TIMEOUT.to_hresult()
        && !PAGING_BACKOFF.swap(true, Ordering::AcqRel)
    {
        tracing::warn!(value, "residency: a paging fence timed out; async paging paused until the queue drains");
    }
    result
}

/// The bounded wait behind [`wait_for`]: `completed` reads the fence,
/// `register` asks it to set the thread's event at `value`. Falls back to
/// polling where no event can be registered.
fn wait_until(
    value: u64,
    deadline: Instant,
    mut completed: impl FnMut() -> u64,
    register: impl FnOnce(HANDLE) -> windows::core::Result<()>,
) -> windows::core::Result<()> {
    let mut done = completed();
    if done < value && Instant::now() < deadline {
        let mut event = PAGING_EVENT.with(|event| *event).filter(|&event| register(event).is_ok());
        let mut spins = 32;
        while done < value {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            if let Some(handle) = event {
                let ms = left.as_millis().clamp(1, u128::from(u32::MAX - 1)) as u32;
                // SAFETY: the event handle stays open through the wait.
                if unsafe { WaitForSingleObject(handle, ms) } == WAIT_FAILED {
                    event = None;
                }
            } else if spins > 0 {
                spins -= 1;
                std::hint::spin_loop();
            } else {
                std::thread::sleep(left.min(PAGING_FALLBACK_POLL));
            }
            done = completed();
        }
    }
    if done < value {
        done = completed();
    }
    match done {
        u64::MAX => Err(DXGI_ERROR_DEVICE_REMOVED.into()),
        done if done >= value => Ok(()),
        _ => Err(ERROR_TIMEOUT.to_hresult().into()),
    }
}

/// For the line of `crate::made`: textures made resident asynchronously,
/// enqueues refused, views that waited, queue waits.
pub(crate) fn async_counts() -> [u64; 4] {
    ASYNC_COUNTS.each_ref().map(|c| c.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::os::windows::io::{AsRawHandle, BorrowedHandle};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::{E_NOTIMPL, ERROR_TIMEOUT, HANDLE, WAIT_TIMEOUT};
    use windows::Win32::Graphics::Direct3D12::{
        D3D12_RESIDENCY_PRIORITY_HIGH, D3D12_RESIDENCY_PRIORITY_LOW, D3D12_RESIDENCY_PRIORITY_MAXIMUM,
        D3D12_RESIDENCY_PRIORITY_MINIMUM, D3D12_RESIDENCY_PRIORITY_NORMAL,
    };
    use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
    use windows::Win32::System::Threading::{SetEvent, WaitForSingleObject};

    use super::{
        GATE_WAIT, Priority, Publication, SETTLE_WAIT, flag_on, may_page_async, publication, room_of, wait_until,
    };

    #[test]
    fn priority_switch_defaults_on_and_respects_opt_out() {
        assert!(flag_on(None));
        assert!(flag_on(Some("1")));
        assert!(flag_on(Some("")));
        for off in ["0", "off", "OFF", "false", "no", " NO "] {
            assert!(!flag_on(Some(off)), "{off:?}");
        }
    }

    #[test]
    fn four_priority_tiers_stay_ordered_within_the_guaranteed_range() {
        let raw = |p: Priority| p.raw().0 as u32;
        assert_eq!(raw(Priority::Critical), D3D12_RESIDENCY_PRIORITY_HIGH.0 as u32);
        assert_eq!(raw(Priority::Normal), D3D12_RESIDENCY_PRIORITY_NORMAL.0 as u32);
        assert_eq!(raw(Priority::Low), D3D12_RESIDENCY_PRIORITY_LOW.0 as u32);
        assert!((D3D12_RESIDENCY_PRIORITY_MINIMUM.0 as u32) < raw(Priority::Low));
        assert!(raw(Priority::Low) < raw(Priority::Normal));
        assert!(raw(Priority::Normal) < raw(Priority::Elevated));
        assert!(raw(Priority::Elevated) < raw(Priority::Critical));
        assert!(raw(Priority::Critical) < D3D12_RESIDENCY_PRIORITY_MAXIMUM.0 as u32);
        let buckets = [Priority::Critical, Priority::Elevated, Priority::Normal, Priority::Low].map(Priority::bucket);
        assert_eq!(buckets, [0, 1, 2, 3]);
    }

    #[test]
    fn waits_are_bounded_short_for_title_slots_and_longer_for_submissions() {
        assert_eq!(SETTLE_WAIT, Duration::from_millis(50));
        assert_eq!(GATE_WAIT, Duration::from_secs(2));
    }

    #[test]
    fn async_paging_needs_room_and_no_backoff() {
        assert!(may_page_async(Some(256 << 20), false));
        assert!(may_page_async(None, false));
        assert!(!may_page_async(Some(0), false));
        assert!(!may_page_async(Some(256 << 20), true));
        assert!(!may_page_async(None, true));
    }

    #[test]
    fn room_is_the_target_less_use_and_none_without_a_budget() {
        let figures = |budget: u64, used: u64| crate::cardmem::Figures { budget, system: budget, used };
        assert_eq!(room_of(None), None);
        assert_eq!(room_of(Some(figures(0, 5))), None);
        let f = figures(8 << 30, 1 << 30);
        assert_eq!(room_of(Some(f)), Some(f.target() - (1 << 30)));
        assert_eq!(room_of(Some(figures(8 << 30, 9 << 30))), Some(0));
    }

    #[test]
    fn publication_reads_ready_waiting_and_lost() {
        assert_eq!(publication(3, 3), Publication::Ready);
        assert_eq!(publication(4, 3), Publication::Ready);
        assert_eq!(publication(2, 3), Publication::Waiting);
        assert_eq!(publication(u64::MAX, 3), Publication::Lost);
    }

    #[test]
    fn completed_paging_fence_skips_event_registration() {
        let deadline = Instant::now() + Duration::from_secs(2);
        wait_until(7, deadline, || 7, |_| panic!("completed fence must not register")).unwrap();
    }

    #[test]
    fn cpu_residency_wait_wakes_when_another_thread_signals_completion() {
        let completed = AtomicU64::new(0);
        let deadline = Instant::now() + Duration::from_secs(2);
        std::thread::scope(|scope| {
            wait_until(
                7,
                deadline,
                || completed.load(Ordering::Acquire),
                |event| {
                    // SAFETY: the event handle stays open through the scoped thread.
                    let event = unsafe { BorrowedHandle::borrow_raw(event.0) };
                    let completed = &completed;
                    scope.spawn(move || {
                        std::thread::sleep(Duration::from_millis(10));
                        completed.store(7, Ordering::Release);
                        // SAFETY: the event handle is still open.
                        unsafe { SetEvent(HANDLE(event.as_raw_handle())) }.unwrap();
                    });
                    Ok(())
                },
            )
            .unwrap();
        });
        assert!(Instant::now() < deadline);
    }

    #[test]
    fn cpu_residency_wait_survives_a_stale_signal() {
        let event = Cell::new(None::<HANDLE>);
        let mut reports = [0, 0, 7].into_iter();
        let deadline = Instant::now() + Duration::from_secs(2);
        wait_until(
            7,
            deadline,
            || {
                // A stale wake, then the real one: each not-yet report
                // signals the event again, as the fence would at 7.
                let done = reports.next().unwrap();
                if done == 0
                    && let Some(handle) = event.get()
                {
                    // SAFETY: the event handle is still open.
                    unsafe { SetEvent(handle) }.unwrap();
                }
                done
            },
            |handle| {
                event.set(Some(handle));
                // SAFETY: the event handle is still open.
                unsafe { SetEvent(handle) }
            },
        )
        .unwrap();
        assert!(Instant::now() < deadline);
        assert!(reports.next().is_none());
        // SAFETY: the event handle is still open.
        assert_eq!(unsafe { WaitForSingleObject(event.get().unwrap(), 0) }, WAIT_TIMEOUT);
    }

    #[test]
    fn cpu_residency_wait_rejects_device_removal() {
        let deadline = Instant::now() + Duration::from_secs(2);
        let error = wait_until(1, deadline, || u64::MAX, |_| panic!("removed device must not register")).unwrap_err();
        assert_eq!(error.code(), DXGI_ERROR_DEVICE_REMOVED);
    }

    #[test]
    fn cpu_residency_wait_rechecks_completion_at_the_deadline() {
        let mut reports = [0, 1].into_iter();
        wait_until(1, Instant::now(), || reports.next().unwrap(), |_| panic!("expired deadline must not register"))
            .unwrap();
        assert!(reports.next().is_none());
    }

    #[test]
    fn stalled_paging_obeys_the_cpu_deadline() {
        for registration in [Ok(()), Err(E_NOTIMPL.into())] {
            let began = Instant::now();
            let limit = Duration::from_millis(5);
            let error = wait_until(1, began + limit, || 0, |_| registration).unwrap_err();
            assert_eq!(error.code(), ERROR_TIMEOUT.to_hresult());
            assert!(began.elapsed() >= limit);
            assert!(began.elapsed() < Duration::from_secs(2));
        }
    }
}
