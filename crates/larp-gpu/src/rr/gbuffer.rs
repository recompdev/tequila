//! Watches `OMSetRenderTargets` bindings to track the title's G-buffer pass at render
//! size (or any pass named by `LARP_RR_GBUFFER`), plus optional `LARP_RR_PROBE=<n>`
//! binding dump to inspect target formats on unknown scenes/builds.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use smallvec::SmallVec;

use super::Map;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    resource: usize,
    view_format: u32,
    format: u32,
    width: u64,
    height: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Bound {
    pub frame: u64,
    pub slots: SmallVec<[usize; 8]>,
    pub depth: usize,
    pub size: [u32; 2],
}

const MAX_CACHED_SIZES: usize = 8;

/// Frames a G-buffer binding stays in the cache: older ones (a menu, a load,
/// a size the title stopped binding) are dropped as the next is recorded.
/// The guides' own age limit (`crate::rr`, at most 4 frames) is tighter.
pub(crate) const FRESH_FRAMES: u64 = 8;

/// Frames the largest G-buffer seen is kept over smaller ones of the same
/// layout ([`SizeCache::record_guarded`]).
const REPLACED_AFTER: u64 = 2;

/// Smaller G-buffer binds passed over for the scene's own.
static SMALLER_PASSED: AtomicU64 = AtomicU64::new(0);

/// `LARP_RR_CUT_GUIDES=1` (off): the frame of a camera cut, and the first one
/// after presents without the upscaler (a menu, a film, a loading screen),
/// take the G-buffer of the frame before where their own is not bound yet.
///
/// The title's threads record a frame's passes out of order, the upscaler
/// often ahead of the G-buffer of its own frame. Any other frame goes on with
/// the targets last bound then: they are the same ones each frame, and hold
/// this frame's G-buffer by the time the card gets to the upscaler. These two
/// kinds of frames dropped them and went up without a denoiser, its history
/// begun one frame late.
fn over_cuts() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::renderopt::enabled("LARP_RR_CUT_GUIDES"))
}

#[derive(Default)]
struct SizeCache {
    entries: Vec<Bound>,
    /// The frame of the last cut ([`over_cuts`]): what was bound before it
    /// serves the dispatch of the cut and none after.
    cut: u64,
    /// The frame the upscaler was last recorded in, and the frames presented
    /// without it before that one.
    dispatched: u64,
    paused: u64,
}

impl SizeCache {
    /// The upscaler is being recorded in frame `now` ([`over_cuts`]).
    fn dispatching(&mut self, now: u64) {
        // Not bound again since the cut: the scene behind it has no G-buffer.
        let cut = self.cut;
        self.entries.retain(|bound| bound.frame >= cut);
        let before = std::mem::replace(&mut self.dispatched, now);
        self.paused = if before == 0 { 0 } else { now.saturating_sub(before + 1) };
    }

    /// [`SizeCache::latest_for`] for the dispatch being recorded. The title
    /// drew no scene in the frames presented without the upscaler: they do
    /// not age a binding.
    fn serving(&self, render: [u32; 2]) -> Option<Bound> {
        let mut bound = self.latest_for(render)?;
        if self.paused != 0 {
            bound.frame = self.dispatched.min(bound.frame + self.paused);
        }
        Some(bound)
    }

    fn record(&mut self, bound: Bound) {
        if let Some(existing) = self.entries.iter_mut().find(|e| e.size == bound.size) {
            *existing = bound;
            return;
        }
        if self.entries.len() >= MAX_CACHED_SIZES
            && let Some((oldest, _)) = self.entries.iter().enumerate().min_by_key(|(_, e)| e.frame)
        {
            self.entries.swap_remove(oldest);
        }
        self.entries.push(bound);
    }

    /// Records `bound` unless it is an auxiliary pass: a smaller set of the
    /// same formats bound while a larger one was bound in the last
    /// [`REPLACED_AFTER`] frames, and not of the render size the upscaler
    /// runs at (`render`). Such a pass (a lower-resolution pass of its own)
    /// would evict the scene's G-buffer from the cache and churn it each
    /// frame; once the larger one is no longer bound (a smaller scene after
    /// a mode change) any size is taken. Entries older than
    /// [`FRESH_FRAMES`] are dropped first. Ported from larp-more-better
    /// v0.6.3 (GPL-3.0-or-later, `gbuffer.rs`).
    fn record_guarded(&mut self, bound: Bound, render: Option<[u32; 2]>) -> bool {
        self.entries.retain(|e| bound.frame.saturating_sub(e.frame) <= FRESH_FRAMES);
        let auxiliary = Some(bound.size) != render
            && self.entries.iter().any(|kept| {
                (bound.size[0] < kept.size[0] || bound.size[1] < kept.size[1])
                    && bound.frame.saturating_sub(kept.frame) < REPLACED_AFTER
            });
        if auxiliary {
            SMALLER_PASSED.fetch_add(1, Relaxed);
            return false;
        }
        self.record(bound);
        true
    }

    fn reset(&mut self, keep_frame: Option<u64>) {
        self.entries.retain(|bound| Some(bound.frame) == keep_frame);
    }

    fn latest_for(&self, render: [u32; 2]) -> Option<Bound> {
        self.entries.iter().find(|b| b.size == render).cloned()
    }

    fn latest(&self) -> Option<Bound> {
        self.entries.iter().max_by_key(|b| b.frame).cloned()
    }
}

/// Textures by the title's address of each, as last bound. A binding holds
/// addresses only: over a pause of any length the title can have let its
/// targets go and made other textures there ([`over_cuts`]).
struct Targets<T>(Vec<(usize, Weak<T>)>);

impl<T> Targets<T> {
    fn note(&mut self, at: usize, texture: &Arc<T>) {
        if self.still(at, texture) {
            return;
        }
        // Those let go leave the list here.
        self.0.retain(|(known, was)| *known != at && was.strong_count() != 0);
        self.0.push((at, Arc::downgrade(texture)));
    }

    /// Whether `texture`, now at `at`, is the one last bound there.
    fn still(&self, at: usize, texture: &Arc<T>) -> bool {
        self.0.iter().any(|(known, was)| *known == at && std::ptr::eq(was.as_ptr(), Arc::as_ptr(texture)))
    }
}

static TARGETS: Mutex<Targets<crate::resource::HostTexture>> = Mutex::new(Targets(Vec::new()));

fn still_bound(at: usize) -> bool {
    let Some(held) = crate::resource::held_texture(at) else { return false };
    let Some(texture) = crate::resource::host_copy_made(held.get()) else { return false };
    TARGETS.lock().unwrap_or_else(|e| e.into_inner()).still(at, &texture)
}

static LATEST: Mutex<SizeCache> = Mutex::new(SizeCache { entries: Vec::new(), cut: 0, dispatched: 0, paused: 0 });

pub(super) fn reset(keep_frame: Option<u64>) {
    let mut cache = LATEST.lock().unwrap_or_else(|e| e.into_inner());
    match keep_frame.filter(|_| over_cuts()) {
        Some(now) => cache.cut = now,
        None => cache.reset(keep_frame),
    }
}

/// The upscaler is being recorded, before a cut's [`reset`].
pub(crate) fn dispatching() {
    if over_cuts() {
        LATEST.lock().unwrap_or_else(|e| e.into_inner()).dispatching(crate::queue::presented() + 1);
    }
}

pub(crate) fn latest() -> Option<Bound> {
    LATEST.lock().unwrap_or_else(|e| e.into_inner()).latest()
}

// Capture the exact binding inspected by gather on this recording thread.
// A concurrent bind after the miss must not change the menu decision.
thread_local! {
    static STALE_GAP: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn gather_with_gap<T>(gather: impl FnOnce() -> T) -> (T, Option<u64>) {
    let previous = STALE_GAP.take();
    let result = gather();
    (result, STALE_GAP.replace(previous))
}

pub(crate) fn latest_for(render: [u32; 2]) -> Option<Bound> {
    let (bound, over_pause) = {
        let cache = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        (cache.latest_for(render)?, cache.serving(render)?)
    };
    // With other textures at its addresses it is as old as it is.
    let same = over_pause.frame != bound.frame && bound.slots.iter().all(|&at| at == 0 || still_bound(at));
    let bound = if same { over_pause } else { bound };
    let gap = (crate::queue::presented() + 1).checked_sub(bound.frame);
    STALE_GAP.set(gap.filter(|&age| age > super::fresh_frames()));
    Some(bound)
}

pub(crate) fn pass_key(formats: &[u32]) -> String {
    let formats: Vec<String> = formats.iter().map(|&f| if f == 0 { "_".to_owned() } else { f.to_string() }).collect();
    format!("pass:{}", formats.join("/"))
}

/// Whether a binding's pass key is wanted: by the first match's log line
/// (until `logged`) or by an active probe. A matched G-buffer pass is bound
/// each frame, and its key otherwise goes nowhere.
fn should_format_pass_key(logged: bool, probe_active: bool) -> bool {
    !logged || probe_active
}

/// The probe observes all passes. Normal tracking needs a depth view and
/// exactly the configured number of color slots, including null slots.
pub(crate) fn active(targets: usize, has_depth: bool) -> bool {
    probe_frames().is_some()
        || tracking_map(targets, has_depth && (super::ready() || crate::rayregen::active()), super::map).is_some()
}

// Only the parsed layout is fixed for the run. Recheck readiness at each
// binding and again once the host views have been resolved.
fn tracking_map<'a>(
    targets: usize,
    eligible: bool,
    configured: impl FnOnce() -> Option<Result<&'a Map, &'a str>>,
) -> Option<&'a Map> {
    if !eligible {
        return None;
    }
    configured()?.ok().filter(|map| map.pass.len() == targets)
}

fn probe_frames() -> Option<u64> {
    static FRAMES: OnceLock<Option<u64>> = OnceLock::new();
    let frames = (*FRAMES.get_or_init(|| {
        let val = std::env::var("LARP_RR_PROBE").or_else(|_| std::env::var("DARNER_RR_PROBE")).ok()?;
        match val.trim().parse::<u64>().ok()? {
            0 => None,
            1 => Some(120),
            n => Some(n.min(10_000)),
        }
    }))?;
    (!PROBE.finished.load(Relaxed) && super::has_evaluated()).then_some(frames)
}

fn probe_dir() -> PathBuf {
    std::env::var_os("LARP_RR_PROBE_DIR")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

#[derive(Default)]
struct Entry {
    count: u64,
    first_order: usize,
    last_frame: u64,
    depth_format: u32,
    depth_resource: usize,
    example: Vec<Slot>,
}

struct Probe {
    frames: u64,
    first_frame: Option<u64>,
    bindings: u64,
    entries: BTreeMap<String, Entry>,
}

#[derive(Default)]
struct Capture {
    finished: AtomicBool,
    probe: Mutex<Option<Probe>>,
}

static PROBE: Capture = Capture { finished: AtomicBool::new(false), probe: Mutex::new(None) };
const G_BUFFER_LIKE: (usize, u64, u32) = (3, 640, 360);

fn looks_like_gbuffer(slots: &[Slot]) -> bool {
    let mut live = 0;
    for slot in slots.iter().filter(|s| s.resource != 0) {
        if slot.width < G_BUFFER_LIKE.1 || slot.height < G_BUFFER_LIKE.2 {
            return false;
        }
        live += 1;
    }
    live >= G_BUFFER_LIKE.0
}

fn fits(slots: &[Slot], map: &Map, has_depth: bool) -> Option<[u32; 2]> {
    if !has_depth || slots.len() != map.pass.len() {
        return None;
    }
    if !slots.iter().zip(&map.pass).all(|(s, &f)| {
        if f == 0 { s.resource == 0 } else { s.resource != 0 && s.view_format == f }
    }) {
        return None;
    }
    let mut size: Option<[u32; 2]> = None;
    for (_, slot) in map.slots() {
        let s = slots.get(slot)?;
        if s.resource == 0 || s.width == 0 || s.height == 0 {
            return None;
        }
        let target = [u32::try_from(s.width).ok()?, s.height];
        if *size.get_or_insert(target) != target {
            return None;
        }
    }
    size
}

impl Capture {
    fn record(
        &self,
        frame: u64,
        slots: &[Slot],
        depth_resource: usize,
        depth_format: u32,
        key: &str,
        frames: u64,
    ) -> Option<(u64, Probe)> {
        let mut guard = self.probe.lock().unwrap_or_else(|e| e.into_inner());
        // A different thread may have finished between the binding check and this lock.
        if self.finished.load(Relaxed) {
            return None;
        }
        let probe = guard.get_or_insert_with(|| Probe {
            frames,
            first_frame: None,
            bindings: 0,
            entries: BTreeMap::new(),
        });
        if probe.first_frame.is_none() {
            if !looks_like_gbuffer(slots) {
                return None;
            }
            probe.first_frame = Some(frame);
        }
        let first = probe.first_frame.unwrap_or(frame);
        if frame < first + probe.frames {
            probe.bindings += 1;
            let order = probe.entries.len() + 1;
            let entry = probe.entries.entry(key.to_owned()).or_insert_with(|| Entry {
                first_order: order,
                ..Default::default()
            });
            entry.count += 1;
            entry.last_frame = frame;
            entry.depth_format = depth_format;
            entry.depth_resource = depth_resource;
            slots.clone_into(&mut entry.example);
            return None;
        }
        self.finished.store(true, Relaxed);
        guard.take().map(|probe| (first, probe))
    }
}

fn record_probe(frame: u64, slots: &[Slot], depth_resource: usize, depth_format: u32, key: &str, frames: u64) {
    if let Some((start, probe)) = PROBE.record(frame, slots, depth_resource, depth_format, key, frames) {
        let end = start + probe.frames - 1;
        let mut rows: Vec<_> = probe.entries.iter().collect();
        rows.sort_by_key(|(_, e)| (std::cmp::Reverse(e.count), e.first_order));
        let mut body = String::new();
        let _ = writeln!(body, "# Ray Reconstruction G-buffer probe: {} bindings across frames {start}..{}", probe.bindings, start + probe.frames);
        for (k, e) in rows {
            let _ = writeln!(body, "{}  (count={}, order={}, last_frame={}, depth={:#x} f{})", k, e.count, e.first_order, e.last_frame, e.depth_resource, e.depth_format);
            for (i, s) in e.example.iter().enumerate() {
                let _ = writeln!(body, "  slot {i}: res={:#x} view=f{} tex=f{} {}x{}", s.resource, s.view_format, s.format, s.width, s.height);
            }
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let path = probe_dir().join(format!("rr-gbuffer-{secs}.txt"));
        match std::fs::write(&path, body) {
            Ok(()) => tracing::info!(path = %path.display(), frames = format_args!("{start}..={end}"), "LARP_RR_PROBE: wrote G-buffer bindings"),
            Err(e) => tracing::warn!(path = %path.display(), "LARP_RR_PROBE: write failed: {e}"),
        }
    }
}

/// Inspects an `OMSetRenderTargets` binding with `(resource_address, rtv_view_format)` per slot.
pub(crate) fn bound(slots: &[(usize, u32)], depth_resource: usize, depth_format: u32, complete: bool) {
    let eligible = complete && depth_resource != 0 && (super::ready() || crate::rayregen::active());
    let map = tracking_map(slots.len(), eligible, super::map).filter(|map| {
        slots.iter().zip(&map.pass).all(|(&(resource, format), &expected)| {
            if resource == 0 { expected == 0 } else { expected != 0 && (format == 0 || format == expected) }
        })
    });
    let want_probe = probe_frames();
    if map.is_none() && want_probe.is_none() {
        return;
    }
    // D3D12 binds 8 render targets at most: no allocation for a binding.
    let resolved: SmallVec<[Slot; 8]> = slots
        .iter()
        .map(|&(resource, view_format)| {
            let Some(held) = crate::resource::held_texture(resource) else {
                return Slot { resource: 0, view_format: 0, format: 0, width: 0, height: 0 };
            };
            let Some(host_tex) = crate::resource::host_copy_made(held.get()) else {
                return Slot { resource: 0, view_format: 0, format: 0, width: 0, height: 0 };
            };
            if map.is_some() && over_cuts() {
                TARGETS.lock().unwrap_or_else(|e| e.into_inner()).note(resource, &host_tex);
            }
            // SAFETY: live host texture while `held` keeps the title resource referenced.
            let desc = unsafe { host_tex.texture.GetDesc() };
            Slot {
                resource,
                view_format: if view_format != 0 { view_format } else { desc.Format.0 as u32 },
                format: desc.Format.0 as u32,
                width: desc.Width,
                height: desc.Height,
            }
        })
        .collect();
    let frame = crate::queue::presented() + 1;
    static LOGGED: AtomicBool = AtomicBool::new(false);
    let probing = want_probe.is_some();
    let key = should_format_pass_key(LOGGED.load(Relaxed), probing).then(|| {
        let formats: SmallVec<[u32; 8]> = resolved.iter().map(|s| if s.resource == 0 { 0 } else { s.view_format }).collect();
        pass_key(&formats)
    });
    if let Some(map) = map && let Some(size) = fits(&resolved, map, depth_resource != 0) {
        if !LOGGED.swap(true, Relaxed) {
            let key = key.as_deref().unwrap_or_default();
            let slot_desc: Vec<(usize, u32, u32)> = resolved
                .iter()
                .enumerate()
                .map(|(i, s)| (i, s.view_format, s.format))
                .collect();
            tracing::info!(pass = %key, ?size, slots = ?slot_desc, "Ray Reconstruction: G-buffer pass matched");
        }
        let render = crate::dlss::dispatch_sizes().map(|[w, h, _, _]| [w, h]);
        let kept = LATEST.lock().unwrap_or_else(|e| e.into_inner()).record_guarded(
            Bound { frame, slots: resolved.iter().map(|s| s.resource).collect(), depth: depth_resource, size },
            render,
        );
        if kept {
            crate::cutlog::gbuffer(resolved.iter().map(|s| s.resource));
        }
        if !kept {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::info!(
                    ?size,
                    "Ray Reconstruction: a smaller G-buffer pass passed over for the scene's own (said once; counted)"
                );
            }
        }
    }
    if let (Some(frames), Some(key)) = (want_probe, &key) {
        record_probe(frame, &resolved, depth_resource, depth_format, key, frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracking_rechecks_eligibility_and_requires_an_exact_valid_layout() {
        let map = Map::parse(super::super::BUILT_IN).unwrap();
        let configured = || Some(Ok(&map));
        assert!(tracking_map(6, false, || panic!("disabled or missing depth")).is_none());
        assert_eq!(tracking_map(6, true, configured), Some(&map));
        assert!(tracking_map(6, false, configured).is_none());
        assert_eq!(tracking_map(6, true, configured), Some(&map));
        assert!(tracking_map(5, true, configured).is_none());
        assert!(tracking_map(7, true, configured).is_none());
        assert!(tracking_map(6, true, || None).is_none());
        assert!(tracking_map(6, true, || Some(Err("invalid"))).is_none());
    }

    #[test]
    fn separate_roughness_must_match_size_but_unused_targets_need_only_match_format() {
        let map = Map::parse("pass:10/28/41/34,albedo:1,specular:1,normals:0,roughness:2").unwrap();
        let mut slots = [10, 28, 41, 34].map(|format| Slot {
            resource: format as usize, view_format: format, format, width: 1280, height: 720,
        });
        slots[3].width = 640;
        assert_eq!(fits(&slots, &map, true), Some([1280, 720]));
        slots[3].view_format = 28;
        assert_eq!(fits(&slots, &map, true), None);
        slots[3].view_format = 34;
        slots[2].width = 640;
        assert_eq!(fits(&slots, &map, true), None);
        for slot in &mut slots {
            slot.width = u64::from(u32::MAX) + 1;
        }
        assert_eq!(fits(&slots, &map, true), None);
        for slot in &mut slots {
            slot.width = 0;
        }
        assert_eq!(fits(&slots, &map, true), None);
    }

    #[test]
    fn a_completed_probe_detaches_its_samples_and_cannot_restart() {
        let capture = Capture::default();
        let slots = [Slot { resource: 1, view_format: 28, format: 28, width: 1280, height: 720 }; 3];
        assert!(capture.record(1, &slots[..2], 1, 40, "small", 2).is_none());
        let mut small = slots;
        small[2].width = 639;
        assert!(capture.record(2, &small, 1, 40, "small", 2).is_none());
        assert!(capture.record(5, &slots, 1, 40, "main", 2).is_none());
        assert!(capture.record(5, &[], 0, 0, "depthless", 2).is_none());
        assert!(capture.record(6, &slots, 2, 40, "main", 2).is_none());
        let (first, report) = std::thread::scope(|scope| {
            let finish = || capture.record(7, &[], 0, 0, "later", 2);
            let other = scope.spawn(finish);
            finish().xor(other.join().unwrap()).expect("exactly one report")
        });
        assert_eq!((first, report.bindings), (5, 3));
        assert_eq!(report.entries.len(), 2);
        assert_eq!(report.entries["depthless"].first_order, 2);
        assert_eq!(report.entries["main"].count, 2);
        assert_eq!(report.entries["main"].example, slots);
        assert_eq!(report.entries["main"].depth_resource, 2);
        assert!(capture.finished.load(Relaxed));
        assert!(capture.record(8, &slots, 1, 40, "late", 2).is_none());
        assert!(capture.probe.lock().unwrap().is_none());
    }

    #[test]
    fn mapped_slots_preserve_nulls_and_check_optional_motion_size() {
        let map = Map::parse("pass:10/_/28/34,albedo:2,specular:2,normals:0,roughness:0a,specmv:3").unwrap();
        let mut slots = [10, 0, 28, 34].map(|format| Slot {
            resource: format as usize, view_format: format, format, width: 1280, height: 720,
        });
        assert_eq!(fits(&slots, &map, true), Some([1280, 720]));
        assert_eq!(fits(&slots, &map, false), None);
        assert_eq!(fits(&slots[..3], &map, true), None);
        slots[1].resource = 1;
        assert_eq!(fits(&slots, &map, true), None);
        slots[1].resource = 0;
        slots[3].height = 360;
        assert_eq!(fits(&slots, &map, true), None);
    }

    #[test]
    fn a_cut_keeps_only_new_bindings_and_a_target_reset_forgets_all_addresses() {
        let mut cache = SizeCache::default();
        let main = [1920, 1080];
        let aux = [1280, 720];
        cache.record(Bound { frame: 12, slots: smallvec::smallvec![1], depth: 10, size: main });
        cache.record(Bound { frame: 13, slots: smallvec::smallvec![2], depth: 11, size: aux });
        cache.reset(Some(13));
        assert!(cache.latest_for(main).is_none());
        assert_eq!(cache.latest_for(aux).unwrap().frame, 13);
        cache.reset(None);
        assert!(cache.latest().is_none());
    }

    const MAIN: [u32; 2] = [2560, 1440];

    fn bind(frame: u64) -> Bound {
        Bound { frame, slots: smallvec::smallvec![1], depth: 10, size: MAIN }
    }

    fn frame_served(cache: &SizeCache) -> Option<u64> {
        cache.serving(MAIN).map(|bound| bound.frame)
    }

    #[test]
    fn over_a_cut_the_frame_before_serves_one_dispatch() {
        let mut cache = SizeCache::default();
        cache.record(bind(10));
        // The upscaler of the cut is recorded ahead of its frame's G-buffer.
        cache.dispatching(11);
        cache.cut = 11;
        assert_eq!(frame_served(&cache), Some(10));
        cache.record(bind(11));
        cache.dispatching(12);
        assert_eq!(frame_served(&cache), Some(11), "bound again since: the next frame goes on");
        // A cut to a scene without a G-buffer, and another cut right after.
        cache.cut = 12;
        assert_eq!(frame_served(&cache), Some(11));
        cache.dispatching(13);
        cache.cut = 13;
        assert_eq!(frame_served(&cache), None);
    }

    #[test]
    fn presents_without_the_upscaler_do_not_age_a_binding() {
        let mut cache = SizeCache::default();
        cache.record(bind(10));
        cache.dispatching(11);
        assert_eq!(frame_served(&cache), Some(10));
        // A menu of 300 presents: as old as it was at the dispatch before.
        cache.dispatching(312);
        assert_eq!(frame_served(&cache), Some(310));
        // This frame's own binding stays this frame's.
        cache.record(bind(312));
        assert_eq!(frame_served(&cache), Some(312));
        // The upscaler runs on without a G-buffer: stale as before.
        cache.dispatching(320);
        cache.dispatching(321);
        assert_eq!(frame_served(&cache), Some(312));
        // Stale before the pause, stale after it.
        cache.dispatching(421);
        assert_eq!(frame_served(&cache), Some(411));
    }

    #[test]
    fn another_texture_at_the_address_of_a_target_is_told_from_it() {
        let mut targets = Targets(Vec::new());
        let bound = Arc::new(1);
        targets.note(0x10, &bound);
        targets.note(0x10, &bound);
        assert!(targets.still(0x10, &bound));
        assert!(!targets.still(0x20, &bound));
        // Let go in a pause, and another one made at its address.
        drop(bound);
        let other = Arc::new(1);
        assert!(!targets.still(0x10, &other));
        targets.note(0x10, &other);
        assert!(targets.still(0x10, &other));
        assert_eq!(targets.0.len(), 1);
        drop(other);
        targets.note(0x30, &Arc::new(1));
        assert_eq!(targets.0.len(), 1, "one let go does not stay in the list");
    }

    #[test]
    fn auxiliary_pass_does_not_overwrite_main_render_size() {
        let mut cache = SizeCache::default();
        cache.record(Bound { frame: 100, slots: smallvec::smallvec![1, 2, 3], depth: 10, size: [2560, 1440] });
        cache.record(Bound { frame: 100, slots: smallvec::smallvec![9, 8, 7], depth: 11, size: [1024, 1024] });
        let main = cache.latest_for([2560, 1440]).expect("main render size must stay cached");
        assert_eq!(main.slots.as_slice(), &[1, 2, 3]);
        assert_eq!(main.frame, 100);
        assert!(!main.slots.spilled());
    }

    #[test]
    fn latest_for_returns_none_when_only_other_size_exists() {
        let mut cache = SizeCache::default();
        cache.record(Bound { frame: 100, slots: smallvec::smallvec![9, 8, 7], depth: 10, size: [1024, 1024] });
        assert!(cache.latest_for([2560, 1440]).is_none());
        assert_eq!(cache.latest().map(|b| b.size), Some([1024, 1024]));
    }

    #[test]
    fn same_size_new_frame_overwrites_old_frame_and_evicts_oldest_over_cap() {
        let mut cache = SizeCache::default();
        cache.record(Bound { frame: 10, slots: smallvec::smallvec![1], depth: 10, size: [2560, 1440] });
        cache.record(Bound { frame: 11, slots: smallvec::smallvec![2], depth: 11, size: [2560, 1440] });
        let updated = cache.latest_for([2560, 1440]).unwrap();
        assert_eq!(updated.frame, 11);
        assert_eq!(updated.slots.as_slice(), &[2]);

        for i in 1..=MAX_CACHED_SIZES {
            cache.record(Bound { frame: 20 + i as u64, slots: smallvec::smallvec![i], depth: 10, size: [640 + i as u32, 480] });
        }
        assert!(cache.latest_for([2560, 1440]).is_none(), "oldest size must be evicted when cap is exceeded");
    }

    #[test]
    fn a_smaller_auxiliary_pass_never_displaces_the_scenes_gbuffer() {
        let main = [2560, 1440];
        let aux = [1024, 576];
        let mut cache = SizeCache::default();
        assert!(cache.record_guarded(Bound { frame: 100, slots: smallvec::smallvec![1], depth: 10, size: main }, Some(main)));
        // Same frame and the next: passed over.
        assert!(!cache.record_guarded(Bound { frame: 100, slots: smallvec::smallvec![9], depth: 11, size: aux }, Some(main)));
        assert!(!cache.record_guarded(Bound { frame: 101, slots: smallvec::smallvec![9], depth: 11, size: aux }, Some(main)));
        assert!(cache.latest_for(aux).is_none());
        assert_eq!(cache.latest().map(|b| b.size), Some(main), "the fallback message names the scene's size");
        // The render size itself is never passed over (a smaller scene after a mode change).
        assert!(cache.record_guarded(Bound { frame: 101, slots: smallvec::smallvec![5], depth: 10, size: aux }, Some(aux)));
        // REPLACED_AFTER frames without the larger one: any size is taken.
        let other = [1280, 720];
        assert!(cache.record_guarded(Bound { frame: 100 + REPLACED_AFTER, slots: smallvec::smallvec![6], depth: 10, size: other }, None));
        // A larger set is always taken.
        assert!(cache.record_guarded(Bound { frame: 103, slots: smallvec::smallvec![7], depth: 10, size: [3840, 2160] }, None));
    }

    #[test]
    fn stale_bindings_leave_the_cache_after_fresh_frames() {
        let mut cache = SizeCache::default();
        cache.record(Bound { frame: 10, slots: smallvec::smallvec![1], depth: 10, size: [1920, 1080] });
        assert!(cache.record_guarded(Bound { frame: 10 + FRESH_FRAMES, slots: smallvec::smallvec![2], depth: 10, size: [3840, 2160] }, None));
        assert!(cache.latest_for([1920, 1080]).is_some(), "still within FRESH_FRAMES");
        assert!(cache.record_guarded(Bound { frame: 11 + FRESH_FRAMES, slots: smallvec::smallvec![3], depth: 10, size: [3840, 2160] }, None));
        assert!(cache.latest_for([1920, 1080]).is_none(), "older than FRESH_FRAMES");
        assert_eq!(FRESH_FRAMES, 8);
        assert_eq!(REPLACED_AFTER, 2);
    }

    #[test]
    fn pass_key_is_formatted_only_for_the_first_match_log_or_a_probe() {
        assert!(should_format_pass_key(false, false), "the first match logs its key");
        assert!(should_format_pass_key(false, true));
        assert!(should_format_pass_key(true, true), "a probe records every key");
        assert!(!should_format_pass_key(true, false), "logged and no probe: no key to format");
    }
}
