//! AMD FSR in place of the title's FidelityFX upscaler: the second answer
//! of [`crate::dlss`], whose four entry points pass a context made for FSR
//! here. The title's descriptions are FidelityFX's public API, the same
//! structures AMD's PC runtime takes ([`crate::ffx`]), so FSR is the title's
//! own calls passed on with what names the console replaced by the host's:
//! the backend description, the command list and the resources.
//!
//! The runtime picks the newest upscaler the card has (FSR 4 on the AMD
//! cards that have it, else FSR 3.1); [`version`] says which.
//!
//! AMD's documents ask that every input be readable by a compute shader
//! when the dispatch is recorded, and the output writable
//! (`super-resolution-upscaler.md`, "Input resources"). A title texture's
//! host texture is driven by enhanced barriers alone (`crate::barriers`),
//! and is in the layout the title's barriers leave it in: the state the
//! title states in the description. So each resource is stated as the
//! title states it where that holds the read or unordered access the
//! runtime needs; one stated without (the title's reactive and
//! transparency masks, left as its mask pass wrote them,
//! `gctx_ffx_dispatch_pass_q`) is moved for the
//! dispatch and back by a transition of the title's kind
//! ([`crate::barriers::title_transition`]). Not known, the SDK having no
//! backend source: whether the runtime records barriers of its own on what
//! it is handed.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::core::Interface;

use crate::ffx::{self, Header};
use crate::object::This;

/// `ffxCreateContextDescUpscale`.
#[repr(C)]
#[derive(Clone, Copy)]
struct CreateUpscale {
    header: Header,
    flags: u32,
    max_render: [u32; 2],
    max_upscale: [u32; 2],
    message: Option<Message>,
}

/// `ffxCreateContextDescUpscaleVersion`: the version of the headers the
/// descriptions' layout is from.
#[repr(C)]
struct UpscaleVersion {
    header: Header,
    version: u32,
}

/// `ffxApiMessage`.
type Message = unsafe extern "C" fn(kind: u32, text: *const u16);

/// `ffxDispatchDescUpscale` (its booleans as bytes, as the title writes
/// them).
#[repr(C)]
#[derive(Clone, Copy)]
struct DispatchUpscale {
    header: Header,
    command_list: *mut c_void,
    /// Colour, depth, motion vectors, exposure, reactive, transparency and
    /// composition, output.
    resources: [ffx::Resource; 7],
    jitter: [f32; 2],
    vectors_scale: [f32; 2],
    render: [u32; 2],
    upscale: [u32; 2],
    sharpen: u8,
    sharpness: f32,
    frame_ms: f32,
    pre_exposure: f32,
    reset: u8,
    planes: [f32; 2],
    fov: f32,
    meters: f32,
    flags: u32,
}

const _: () = {
    assert!(std::mem::size_of::<ffx::Resource>() == 0x30);
    assert!(std::mem::size_of::<CreateUpscale>() == 0x30);
    assert!(std::mem::offset_of!(DispatchUpscale, jitter) == 0x168);
    assert!(std::mem::offset_of!(DispatchUpscale, sharpness) == 0x18C);
    assert!(std::mem::offset_of!(DispatchUpscale, reset) == 0x198);
    assert!(std::mem::size_of::<DispatchUpscale>() == 0x1B0);
};

const OUTPUT: usize = 6;
/// The inputs the dispatch cannot do without: colour, depth, motion
/// vectors.
const REQUIRED: [usize; 3] = [0, 1, 2];

/// `FFX_UPSCALE_ENABLE_*` create flags the frame generation is told.
const DISPLAY_RESOLUTION_MV: u32 = 1 << 1;
const MV_JITTERED: u32 = 1 << 2;
const DEPTH_INVERTED: u32 = 1 << 3;

/// FSR's optional automatic exposure adjustment (`FFX_UPSCALE_ENABLE_AUTO_EXPOSURE`).
const AUTO_EXPOSURE: u32 = 1 << 5;

static WITHOUT_AUTO_EXPOSURE: OnceLock<bool> = OnceLock::new();
static PRE_EXPOSURE: OnceLock<Option<f32>> = OnceLock::new();

/// `LARP_FSR_AUTO_EXPOSURE=0|off|false|no` makes the context without the
/// title's auto-exposure flag (the title's exposure texture and
/// pre-exposure are then all FSR has; on by default as the title asks).
fn parse_without_auto_exposure(value: Option<&str>) -> bool {
    value.is_some_and(|value| matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

fn without_auto_exposure() -> bool {
    *WITHOUT_AUTO_EXPOSURE
        .get_or_init(|| parse_without_auto_exposure(std::env::var("LARP_FSR_AUTO_EXPOSURE").ok().as_deref()))
}

/// `LARP_FSR_PRE_EXPOSURE=<f32>`: a positive, finite pre-exposure given to
/// every dispatch in place of the title's (none: the title's).
fn parse_pre_exposure(value: Option<&str>) -> Option<f32> {
    value?.trim().parse::<f32>().ok().filter(|value| value.is_finite() && *value > 0.0)
}

fn pre_exposure_override() -> Option<f32> {
    *PRE_EXPOSURE.get_or_init(|| parse_pre_exposure(std::env::var("LARP_FSR_PRE_EXPOSURE").ok().as_deref()))
}

/// The title's pre-exposure as FSR takes it: the override if one is set,
/// else the title's where it is finite and above 0, else 1 (a NaN, an
/// infinity or a 0 would poison FSR's history: pink or black blobs).
fn dispatch_pre_exposure(title: f32, over: Option<f32>) -> f32 {
    over.unwrap_or(if title.is_finite() && title > 0.0 { title } else { 1.0 })
}

/// The runtime's answer, at the first ask.
static PREPARED: OnceLock<Result<String, String>> = OnceLock::new();

/// Makes the runtime ready ([`crate::ffx::prepare`]) and checks that it
/// offers an upscaler on the host device. Ok: the line to print; Err: why
/// FSR is not used.
pub fn prepare() -> Result<String, String> {
    PREPARED
        .get_or_init(|| {
            let line = ffx::prepare()?;
            if ffx::versions(ffx::CREATE_UPSCALE).is_empty() {
                return Err(format!("the FidelityFX runtime offers no upscaler on this device ({line})"));
            }
            Ok(line)
        })
        .clone()
}

/// FSR can answer: [`prepare`] found the runtime and an upscaler.
pub fn ready() -> bool {
    PREPARED.get().is_some_and(Result::is_ok)
}

/// The version the last context made runs, as the runtime names it.
static RUNNING: Mutex<Option<String>> = Mutex::new(None);

/// The FSR version that answers: the one the last context made runs, else
/// the newest the runtime offers (the one it picks).
pub fn version() -> Option<String> {
    let running = RUNNING.lock().unwrap_or_else(|e| e.into_inner()).clone();
    running.or_else(|| if ready() { ffx::versions(ffx::CREATE_UPSCALE).into_iter().next().map(|v| v.1) } else { None })
}

/// The runtime's context. Destroyed when the last share goes: the title's
/// context's, and each host list's that recorded a dispatch of it
/// ([`crate::host::HostList::hold`]), let go once it has run: the runtime
/// releases its resources at once.
struct Runtime {
    /// One caller at a time (`crate::ffx::Api`).
    context: Mutex<Upscaler>,
}

// Only a successful dispatch can consume a pending reset. Keep it per
// context and order it with dispatch under the existing runtime lock.
struct Upscaler {
    handle: ffx::Context,
    gap: bool,
}

impl Upscaler {
    fn record(&mut self, requested: bool, dispatch: impl FnOnce(&mut ffx::Context, bool) -> u32) -> (u32, bool) {
        let reset = requested || self.gap;
        let result = dispatch(&mut self.handle, reset);
        self.gap = result != ffx::OK;
        (result, reset)
    }
}

impl Runtime {
    fn missed(&self) {
        self.context.lock().unwrap_or_else(|e| e.into_inner()).gap = true;
    }
}

// SAFETY: the runtime's handle, used under its lock.
unsafe impl Send for Runtime {}
// SAFETY: as above.
unsafe impl Sync for Runtime {}

impl Drop for Runtime {
    fn drop(&mut self) {
        let Some(api) = ffx::api() else { return };
        let context = self.context.get_mut().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a context the runtime made, used by nothing still to run.
        let result = unsafe { (api.destroy)(&mut context.handle, std::ptr::null()) };
        if result != ffx::OK {
            tracing::warn!(result, "FSR: a context could not be destroyed");
        }
        DESTROYED.fetch_add(1, Relaxed);
    }
}

/// The FSR side of a context the title made: the runtime's, if it made one.
pub(crate) struct Context {
    runtime: Option<Arc<Runtime>>,
}

/// Since the start: contexts made and destroyed, and refused.
static CREATED: AtomicU64 = AtomicU64::new(0);
static DESTROYED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
/// Since the last report: dispatches recorded, failed, and with nothing
/// recorded (no host list, resource or context).
static EVALUATED: AtomicU64 = AtomicU64::new(0);
static FAILED: AtomicU64 = AtomicU64::new(0);
static SKIPPED: AtomicU64 = AtomicU64::new(0);

/// The runtime's messages, the first 50.
unsafe extern "C" fn message(kind: u32, text: *const u16) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if text.is_null() || SAID.fetch_add(1, Relaxed) >= 50 {
        return;
    }
    let mut len = 0;
    // SAFETY: the runtime passes a terminated string, valid for the call.
    while unsafe { text.add(len).read() } != 0 {
        len += 1;
    }
    // SAFETY: `len` characters, read above.
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    let kind = if kind == 0 { "error" } else { "warning" };
    tracing::warn!(kind, "FSR: the runtime says: {}", text.trim_end());
}

/// The version description in the chain of the title's creation, if it has
/// one.
fn title_version(desc: *const u8) -> Option<u32> {
    // SAFETY: the title's description, its header first.
    let mut next = unsafe { desc.cast::<Header>().read_unaligned() }.next;
    // (The title chains two: its console backend's and the version.)
    for _ in 0..8 {
        if next.is_null() {
            return None;
        }
        // SAFETY: a description of the title's chain.
        let header = unsafe { next.read_unaligned() };
        if header.kind == ffx::CREATE_UPSCALE_VERSION {
            // SAFETY: `ffxCreateContextDescUpscaleVersion`.
            return Some(unsafe { next.cast::<UpscaleVersion>().read_unaligned() }.version);
        }
        next = header.next;
    }
    None
}

/// The title's `ffxCreateContextDescUpscale` made on the PC runtime: its
/// flags and sizes, its version description, the host device's backend in
/// place of its console's, and a message callback of ours (the title gives
/// none). Returns the context and the runtime's result; a refused context
/// has no runtime, and its dispatches record nothing. `three`: the player
/// asks for FSR 3.1 in place of the runtime's own pick.
pub(crate) fn create(desc: *const u8, three: bool) -> (Context, u32) {
    let _zone = larp_tracy::zone!("upscaler: FSR context");
    // SAFETY: the title's description of this type.
    let title = unsafe { desc.cast::<CreateUpscale>().read_unaligned() };
    let refused = |why: &str, result: u32| {
        REFUSED.fetch_add(1, Relaxed);
        tracing::error!(
            result,
            "FSR: the title's upscaler context was not made: {why}; its dispatches record nothing and the output keeps \
             what it had"
        );
        (Context { runtime: None }, if result == ffx::OK { ffx::ERROR } else { result })
    };
    let Some(api) = ffx::api() else { return refused("no FidelityFX runtime", ffx::ERROR) };
    if ffx::device_removed() {
        return refused("the host device is removed", ffx::ERROR);
    }
    let Some(mut backend) = ffx::backend() else { return refused("no host device", ffx::ERROR) };
    let version = title_version(desc);
    let mut version_desc = UpscaleVersion { header: Header::new(ffx::CREATE_UPSCALE_VERSION), version: version.unwrap_or(0) };
    let flags = if without_auto_exposure() { title.flags & !AUTO_EXPOSURE } else { title.flags };
    let offered = ffx::versions(ffx::CREATE_UPSCALE);
    // (What the context takes of the card is in no pool of the account:
    // the system's figures around its making say it.)
    let memory = |when| {
        if let Some(host) = crate::host::host() {
            host.log_video_memory(when);
        }
    };
    memory("right before the FSR context is made");
    let asked = if three { ffx::newest_3_1(&offered) } else { None };
    if three && asked.is_none() {
        tracing::warn!(?offered, "FSR: 3.1 is asked for, but the runtime does not offer it; its own pick is made");
    }
    // The one asked for, else the runtime's pick (FSR 4 where the card has
    // it), then each FSR 3.x it offers: a refused FSR 4 still leaves the
    // title upscaled.
    let (result, mut context, forced) = ffx::create_with_fallback(&offered, asked, |over| {
        // The chain: upscale -> backend -> [version] -> [override].
        let mut after: *mut Header = over.map_or(std::ptr::null_mut(), |o| &mut o.header);
        if version.is_some() {
            version_desc.header.next = after;
            after = &mut version_desc.header;
        }
        backend.header.next = after;
        let mut create = CreateUpscale {
            header: Header { kind: ffx::CREATE_UPSCALE, next: &mut backend.header },
            flags,
            max_render: title.max_render,
            max_upscale: title.max_upscale,
            message: Some(message as Message),
        };
        let mut context: ffx::Context = std::ptr::null_mut();
        // SAFETY: the runtime's call with a chain of our descriptions, alive
        // for the call.
        let result = unsafe { (api.create)(&mut context, &mut create.header, std::ptr::null()) };
        (result, context)
    });
    memory("right after the FSR context is made");
    if result != ffx::OK || context.is_null() {
        return refused("the runtime refused it", result);
    }
    CREATED.fetch_add(1, Relaxed);
    let running = ffx::provider(&mut context);
    tracing::info!(
        flags = format_args!("{flags:#x}"),
        title_flags = format_args!("{:#x}", title.flags),
        auto_exposure = flags & AUTO_EXPOSURE != 0,
        pre_exposure = pre_exposure_override(),
        asked_3_1 = three,
        fallback = forced != asked,
        max_render = format_args!("{}x{}", title.max_render[0], title.max_render[1]),
        max_upscale = format_args!("{}x{}", title.max_upscale[0], title.max_upscale[1]),
        headers = version.map_or("none".to_owned(), |v| format!("{}.{}.{}", v >> 22, (v >> 12) & 0x3FF, v & 0xFFF)),
        runs = running.as_deref().unwrap_or("?"),
        "FSR: the title's upscaler context made"
    );
    *RUNNING.lock().unwrap_or_else(|e| e.into_inner()) = running;
    let upscaler = Upscaler { handle: context, gap: false };
    (Context { runtime: Some(Arc::new(Runtime { context: Mutex::new(upscaler) })) }, ffx::OK)
}

/// `ffxQuery` on an FSR context: the jitter phase count, jitter offset and
/// memory queries passed to the runtime on its context, with no chain (each
/// is a header, plain values and out pointers into the title's memory).
/// None: not passed (no runtime context, or another query), for
/// [`crate::dlss::query`] to answer.
pub(crate) fn query(ctx: &Context, desc: *mut u8) -> Option<u32> {
    let runtime = ctx.runtime.as_ref()?;
    let api = ffx::api()?;
    // SAFETY: the title's description, its header first.
    let kind = unsafe { desc.cast::<Header>().read_unaligned() }.kind;
    let size = match kind {
        ffx::QUERY_UPSCALE_JITTER_PHASE_COUNT => 0x20,
        ffx::QUERY_UPSCALE_JITTER_OFFSET => 0x28,
        ffx::QUERY_UPSCALE_GPU_MEMORY => 0x18,
        _ => return None,
    };
    let mut copy = [0u64; 5];
    // SAFETY: the title's description of `size` bytes, into ours of 40.
    unsafe { std::ptr::copy_nonoverlapping(desc.cast_const(), copy.as_mut_ptr().cast::<u8>(), size) };
    copy[1] = 0;
    let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: the runtime's context and a description of the type it names.
    Some(unsafe { (api.query)(&mut context.handle, copy.as_mut_ptr().cast()) })
}

fn once_failed(what: &str, result: u32) {
    FAILED.fetch_add(1, Relaxed);
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Relaxed) {
        tracing::error!(
            what,
            result,
            "FSR: a call failed; the title's upscaled picture is not written (said once; counted)"
        );
    }
}

/// The seven slots of a dispatch made ready ([`prepare_dispatch_resources`]):
/// their host resources, the transitions to undo after the runtime's
/// dispatch (`(slot, from_legacy, to_legacy)`), and the `FfxApiResourceState`
/// each is described to FidelityFX in.
struct PreparedResources<T> {
    host: [Option<T>; 7],
    moved: Vec<(usize, u32, u32)>,
    stated: [u32; 7],
}

/// Prepares the 7 FidelityFX upscale slots in sound barrier order (ported
/// from larp-more-better v0.6.3, GPL-3.0-or-later, `fsr.rs`):
/// - A resource that is not format-aliased and needs a layout change is
///   transitioned before it is resolved (`list::uses`), as
///   `dlss::reactive_input` does.
/// - A format-aliased input resolves first, while its untracked placed host
///   copy sits in `LAYOUT_COMMON`, then is transitioned strictly
///   `COMMON (0) -> COMPUTE_READ (0x40)` (never from the producer's title
///   state, which names the other format's texture) and described as
///   `STATE_COMPUTE_READ` so FidelityFX issues no legacy barrier on it.
/// - One resource named in two slots is transitioned once.
fn prepare_dispatch_resources<T>(
    named: [usize; 7],
    title_states: [u32; 7],
    is_alias: [bool; 7],
    has_host_side: impl Fn(usize) -> bool,
    mut transition: impl FnMut(usize, u32, u32),
    mut resolve: impl FnMut(usize) -> Option<T>,
) -> PreparedResources<T> {
    let needs = |i: usize| if i == OUTPUT { ffx::STATE_UNORDERED_ACCESS } else { ffx::STATE_COMPUTE_READ };
    let mut host: [Option<T>; 7] = std::array::from_fn(|_| None);
    let mut moved: Vec<(usize, u32, u32)> = Vec::new();
    let mut stated = title_states;
    for i in (0..7).filter(|&i| !is_alias[i]) {
        let need = needs(i);
        if has_host_side(i) && title_states[i] & need == 0 {
            let (from, to) = (ffx::legacy_state(title_states[i]), ffx::legacy_state(need));
            if !moved.iter().any(|&(j, _, _)| named[j] == named[i]) {
                transition(i, from, to);
                moved.push((i, from, to));
            }
            stated[i] = need;
        }
        host[i] = resolve(i);
    }
    for i in (0..7).filter(|&i| is_alias[i]) {
        host[i] = resolve(i);
        if host[i].is_some() {
            let need = needs(i);
            let to = ffx::legacy_state(need);
            if !moved.iter().any(|&(j, _, _)| named[j] == named[i]) {
                transition(i, 0, to);
                moved.push((i, 0, to));
            }
            stated[i] = need;
        }
    }
    PreparedResources { host, moved, stated }
}

/// `ffxDispatch` on an FSR context: the title's description recorded by the
/// runtime into the title's host list where the dispatch stands, with the
/// host list and host resources in place of the title's (each described as
/// the host texture is, the runtime's views being made of it), and the
/// layer's sharpening ([`crate::sharpen`]; the title asks none).
pub(crate) fn dispatch(ctx: &Context, ctx_flags: u32, desc: *const u8, title_list: This) -> u32 {
    let _zone = larp_tracy::zone!("upscaler: FSR dispatch");
    // SAFETY: the title's description of this type.
    let title = unsafe { desc.cast::<DispatchUpscale>().read_unaligned() };
    let mut code = ffx::ERROR;
    let mut ran = false;
    crate::list::with_state(title_list, |list, state| {
        ran = true;
        // A refused context can still receive dispatches. Resolve the list
        // first so its miss is attached to the correct deferred recording.
        // Match frame generation's device-loss guard. Keep the miss on this
        // list and skip resource transitions as well as the SDK dispatch.
        let api = ffx::api().filter(|_| !ffx::device_removed());
        let (Some(api), Some(runtime)) = (api, ctx.runtime.as_ref()) else {
            if let Some(runtime) = &ctx.runtime {
                runtime.missed();
            }
            SKIPPED.fetch_add(1, Relaxed);
            crate::dlssfg::missed_upscale(Some(title_list));
            return;
        };
        let named = title.resources.map(|r| r.resource as This);
        // Each resource stated as the title states it, where that holds
        // the runtime's use; else moved for the dispatch (module comment),
        // a format-aliased input from its placed copy's COMMON only
        // ([`prepare_dispatch_resources`]).
        let aliases: [Option<This>; 7] =
            std::array::from_fn(|i| (i != OUTPUT).then(|| crate::resource::alias_of(named[i])).flatten());
        let prepared = prepare_dispatch_resources(
            named.map(|r| r as usize),
            title.resources.map(|r| r.state),
            aliases.map(|a| a.is_some()),
            |i| !named[i].is_null() && crate::resource::host_side(named[i]).is_some(),
            |i, from, to| crate::barriers::title_transition(list, named[i] as usize, u32::MAX, from, to),
            |i| match i {
                OUTPUT => crate::dlss::output_resource(list, named[i]),
                _ => crate::dlss::resolved_input(list, named[i], aliases[i]),
            },
        );
        let missing: Vec<usize> = REQUIRED.into_iter().chain([OUTPUT]).filter(|&i| prepared.host[i].is_none()).collect();
        let mut result = None;
        if missing.is_empty() {
            let mut d = title;
            d.header.next = std::ptr::null_mut();
            d.command_list = list.list.as_raw();
            for (i, resource) in d.resources.iter_mut().enumerate() {
                *resource = match prepared.host[i] {
                    Some(h) => ffx::resource(h, prepared.stated[i]),
                    None => ffx::Resource::NONE,
                };
            }
            // The colour and the motion vectors without their broken texels.
            if let [Some(color), _, Some(vectors), ..] = prepared.host {
                let cleaned =
                    crate::dlss::cleaned_inputs(list, state, ctx_flags, color, vectors, title.render, title.upscale);
                for (slot, copy) in [0, 2].into_iter().zip(&cleaned) {
                    if let Some(copy) = copy {
                        d.resources[slot] = ffx::resource(copy, ffx::STATE_COMPUTE_READ);
                    }
                }
                crate::cardzones::own(list, "layer: upscaler (FSR)");
            }
            let sharpness = crate::sharpen::strength();
            d.sharpen = u8::from(sharpness > 0.0);
            d.sharpness = sharpness;
            d.pre_exposure = dispatch_pre_exposure(title.pre_exposure, pre_exposure_override());
            if !d.frame_ms.is_finite() || d.frame_ms < 0.0 {
                d.frame_ms = 16.667;
            }
            for j in &mut d.jitter {
                if !j.is_finite() {
                    *j = 0.0;
                }
            }
            let mut context = runtime.context.lock().unwrap_or_else(|e| e.into_inner());
            result = Some(context.record(title.reset != 0, |handle, reset| {
                d.reset = u8::from(reset);
                // SAFETY: the runtime's context, an open host list and live host resources.
                unsafe { (api.dispatch)(handle, &d.header) }
            }));
        } else {
            runtime.missed();
            SKIPPED.fetch_add(1, Relaxed);
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    missing = ?missing,
                    "FSR: a dispatch recorded nothing; a resource the title named (by its place: colour 0, depth 1, \
                     motion vectors 2, output 6) has no host copy, and the output keeps what it had (said once; counted)"
                );
            }
        }
        // Undone in reverse: an alias's COMMON comes back after the rest.
        for &(i, from, to) in prepared.moved.iter().rev() {
            crate::barriers::title_transition(list, named[i] as usize, u32::MAX, to, from);
        }
        let Some((result, reset)) = result else {
            crate::dlssfg::missed_upscale(Some(title_list));
            return;
        };
        // The runtime left the list in a state of its own.
        state.after_foreign(list);
        // The list's run needs the context: destroyed only after it.
        list.hold(Box::new(runtime.clone()));
        if result != ffx::OK {
            crate::dlssfg::missed_upscale(Some(title_list));
            once_failed("dispatching", result);
            return;
        }
        EVALUATED.fetch_add(1, Relaxed);
        code = ffx::OK;
        // The frame's depth, motion vectors and camera, for the frame
        // generated at its present.
        crate::dlssfg::dispatched(
            list,
            title_list,
            &crate::dlssfg::Dispatched {
                depth: named[1],
                vectors: named[2],
                render: title.render,
                upscale: title.upscale,
                vectors_scale: title.vectors_scale,
                jitter: title.jitter,
                reset,
                planes: title.planes,
                fov: title.fov,
                depth_inverted: ctx_flags & DEPTH_INVERTED != 0,
                vectors_jittered: ctx_flags & MV_JITTERED != 0,
                vectors_at_output: ctx_flags & DISPLAY_RESOLUTION_MV != 0,
            },
        );
    });
    if !ran {
        if let Some(runtime) = &ctx.runtime {
            runtime.missed();
        }
        crate::dlssfg::missed_upscale(None);
        SKIPPED.fetch_add(1, Relaxed);
    }
    code
}

/// The FSR part of the upscaler's report line (diagnostics builds).
#[cfg(feature = "diagnostics")]
pub(crate) fn report(frames: f64) -> String {
    let per = |v: &AtomicU64| v.swap(0, Relaxed) as f64 / frames;
    format!(
        "FSR {:.2} dispatched, {:.2} failed, {:.2} with nothing recorded (no host list, resource or context); since \
         the start {} contexts made, {} destroyed, {} refused",
        per(&EVALUATED),
        per(&FAILED),
        per(&SKIPPED),
        CREATED.load(Relaxed),
        DESTROYED.load(Relaxed),
        REFUSED.load(Relaxed),
    )
}

#[cfg(test)]
mod history_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_exposure_switch_turns_off_only_on_explicit_values() {
        assert!(!parse_without_auto_exposure(None));
        assert!(!parse_without_auto_exposure(Some("1")));
        assert!(!parse_without_auto_exposure(Some(" true ")));
        assert!(parse_without_auto_exposure(Some("0")));
        assert!(parse_without_auto_exposure(Some(" off ")));
        assert!(parse_without_auto_exposure(Some("FALSE")));
        assert!(parse_without_auto_exposure(Some("no")));
    }

    #[test]
    fn pre_exposure_override_accepts_only_positive_finite_floats() {
        assert_eq!(parse_pre_exposure(None), None);
        assert_eq!(parse_pre_exposure(Some("0.25")), Some(0.25));
        assert_eq!(parse_pre_exposure(Some(" 1.0 ")), Some(1.0));
        for bad in ["0", "-0.25", "NaN", "inf", "invalid"] {
            assert_eq!(parse_pre_exposure(Some(bad)), None, "{bad}");
        }
    }

    #[test]
    fn dispatch_pre_exposure_sanitizes_the_titles_and_prefers_the_override() {
        assert_eq!(dispatch_pre_exposure(0.5, None), 0.5);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0, -2.0] {
            assert_eq!(dispatch_pre_exposure(bad, None), 1.0, "{bad}");
        }
        assert_eq!(dispatch_pre_exposure(f32::NAN, Some(0.25)), 0.25);
        assert_eq!(dispatch_pre_exposure(3.0, Some(0.25)), 0.25);
    }

    #[test]
    fn prepare_dispatch_resources_orders_non_alias_and_isolates_alias_common_barriers() {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Event {
            Transition(usize, u32, u32),
            Resolve(usize),
        }
        use Event::*;
        let named = [10, 11, 12, 0, 14, 15, 16];
        // 0: aliased colour in RENDER_TARGET; 1: depth already COMPUTE_READ;
        // 2: vectors in UNORDERED_ACCESS; 3: no exposure; 4: aliased reactive
        // in COMPUTE_READ (still COMMON on its placed copy); 5: aliased mask
        // with no host copy; 6: output in RENDER_TARGET.
        let states = [1 << 8, ffx::STATE_COMPUTE_READ, ffx::STATE_UNORDERED_ACCESS, 0, ffx::STATE_COMPUTE_READ, 1 << 8, 1 << 8];
        let aliases = [true, false, false, false, true, true, false];
        let events = std::cell::RefCell::new(Vec::new());
        let prepared = prepare_dispatch_resources(
            named,
            states,
            aliases,
            |i| named[i] != 0 && i != 5,
            |i, from, to| events.borrow_mut().push(Transition(i, from, to)),
            |i| {
                events.borrow_mut().push(Resolve(i));
                (named[i] != 0 && i != 5).then_some(named[i])
            },
        );
        assert_eq!(
            events.into_inner(),
            vec![
                Resolve(1),
                Transition(2, 0x8, 0x40),
                Resolve(2),
                Resolve(3),
                Transition(OUTPUT, 0x4, 0x8),
                Resolve(OUTPUT),
                Resolve(0),
                Transition(0, 0, 0x40),
                Resolve(4),
                Transition(4, 0, 0x40),
                Resolve(5),
            ]
        );
        assert_eq!(prepared.moved, vec![(2, 0x8, 0x40), (OUTPUT, 0x4, 0x8), (0, 0, 0x40), (4, 0, 0x40)]);
        for i in [0, 1, 2, 4] {
            assert_eq!(prepared.stated[i], ffx::STATE_COMPUTE_READ, "slot {i}");
        }
        assert_eq!(prepared.stated[5], 1 << 8, "an alias with no host copy keeps the title's state");
        assert_eq!(prepared.stated[OUTPUT], ffx::STATE_UNORDERED_ACCESS);
        assert!(prepared.host[5].is_none() && prepared.host[3].is_none());
    }

    #[test]
    fn prepare_dispatch_resources_deduplicates_identical_resource_transitions() {
        let named = [20, 20, 30, 30, 0, 0, 40];
        let states = [1 << 8, 1 << 8, 1 << 8, 1 << 8, 0, 0, ffx::STATE_UNORDERED_ACCESS];
        let aliases = [false, false, true, true, false, false, false];
        let mut transitions = Vec::new();
        let prepared = prepare_dispatch_resources(
            named,
            states,
            aliases,
            |i| named[i] != 0,
            |i, from, to| transitions.push((i, from, to)),
            |i| (named[i] != 0).then_some(named[i]),
        );
        assert_eq!(transitions, vec![(0, 0x4, 0x40), (2, 0, 0x40)]);
        assert_eq!(prepared.moved, transitions);
        assert!(prepared.stated[..4].iter().all(|&s| s == ffx::STATE_COMPUTE_READ));
    }
}
