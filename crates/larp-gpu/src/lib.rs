//! D3D12.X on host D3D12.
//!
//! D3D12.X records commands from code inlined into the title, which writes
//! packets into the command list while its put pointer is below a limit and
//! calls the list's method otherwise. Our lists keep the limits at zero, so
//! every command arrives here as a call, to be run on host D3D12. The
//! title's GPU addresses are CPU addresses (console memory is unified).
//!
//! [`device`] is the device object titles create, [`dxgi`] its adapter side,
//! [`resource`] heaps and resources, [`fence`] fences, [`queue`] command
//! queues, [`list`] command allocators and lists, [`descriptor`]
//! descriptor heaps, [`root`] root signatures, [`query`] query heaps,
//! [`signature`] command signatures, [`pipeline`] pipeline states,
//! [`frame`] frame pacing, [`object`] what all console graphics objects
//! share, [`console`] which console model the title sees. Planned:
//! `present` (swap chain).

mod submitzones;
mod submitahead;
pub mod framewaits;
mod abtest;
#[cfg(feature = "aftermath")]
mod aftermath;
mod again;
mod allocators;
mod askwhy;
mod texheap;
mod texslab;
mod coldtargets;
mod barriers;
#[allow(dead_code)]
mod bubbles;
#[allow(dead_code)]
pub(crate) mod bufahead;
mod byteviews;
#[allow(dead_code)]
pub(crate) mod card_pool;
mod cardawake;
#[allow(dead_code)]
pub(crate) mod copyslab;
mod cullfirst;
mod culltrace;
#[allow(dead_code)]
pub(crate) mod directslab;
#[allow(dead_code)]
pub(crate) mod heapahead;
#[allow(dead_code)]
pub(crate) mod hudless;
#[allow(dead_code)]
pub(crate) mod nvapi;
pub mod nvprofile;
#[allow(dead_code)]
pub(crate) mod pacing;
#[allow(dead_code)]
pub(crate) mod present_queue;
pub(crate) mod fgqueue;
#[allow(dead_code)]
pub(crate) mod ramtrim;
mod leaf_shadows;
mod fogsmooth;
pub(crate) mod raw_shadows;
#[allow(dead_code)]
pub(crate) mod rrdecode;
#[allow(dead_code)]
pub(crate) mod rrhit;
/// Beer RR: whether the title's reflections run at full render resolution.
pub use rrhit::set_full_res_reflections;
// Beer RR (`LARP_RR_RAW_TITLE=beer`, off by default): driven by the draw path and
// the DLSS evaluate. The surface guide layers and the hooks/full title modes are
// not wired in Tequila, so parts of the module stay unused.
#[allow(dead_code)]
pub mod rrraw;
pub mod rayregen;
mod pix;
mod made;
mod heaps;
mod refill;
mod sparse;
pub mod cardmem;
#[allow(dead_code)]
pub(crate) mod cache_space;
mod hostmem;
mod depthahead;
mod poolheap;
mod ownedslab;
#[allow(dead_code)]
pub(crate) mod pagetable;
#[allow(dead_code)]
pub(crate) mod tonemap;
pub mod heapfeed;
pub mod hairtiled;
/// What ends the host's render passes, counted.
#[cfg(feature = "diagnostics")]
mod passes;
pub mod pager;
pub mod pieces;
/// Streamed mip levels on the card, under handles (in the title's memory's place).
pub mod mips;
mod detile_gpu;
mod bufobj;
/// The title's freed view slots, held back from its pool while lists in flight can name them.
pub mod slotfree;
/// Diagnostics: what each host descriptor shows, and those that show a destroyed object.
mod shows;
/// Diagnostics: when each picture goes to the screen, the generated ones included.
mod shown;
/// Diagnostics: the slots a material's texture-index table names, by what each names.
#[cfg(feature = "diagnostics")]
pub mod tableslots;
pub mod bvh;
pub mod dlss;
pub mod dlssfg;
pub mod framewarp;
pub mod rr;
pub(crate) mod mip_bias;
pub mod ffx;
pub mod fsr;
pub mod xess;
pub mod xefg;
mod fsrfg;
pub mod capture;
pub mod console;
pub mod copyback;
#[cfg(feature = "diagnostics")]
mod constcheck;
#[cfg(feature = "diagnostics")]
pub mod passrec;
#[cfg(feature = "diagnostics")]
mod copystat;
/// The diagnostics build's counting allocator, for the binary to wrap its
/// own in.
#[cfg(feature = "diagnostics")]
pub use copystat::Counting;
pub mod descriptor;
pub mod device;
mod draw;
mod drivercache;
pub mod dxgi;
pub mod fence;
pub mod frame;
pub mod reno4;
pub mod hdr;
mod finals;
pub mod cardzones;
mod fillclose;
mod formatviews;
mod hairtables;
mod halves;
mod host;
mod indirect;
pub mod list;
#[cfg(feature = "diagnostics")]
mod loopreport;
pub mod object;
pub mod overlay;
mod perf_flags;
pub mod pipeline;
mod primitive;
pub mod query;
pub mod queue;
mod queues;
pub mod reflex;
pub mod antilag;
pub mod streamline;
pub mod regions;
mod residency;
pub mod resource;
pub mod root;
pub mod rootsize;
mod renderopt;
mod rt;
mod rtmiss;
mod sampler;
pub mod shader_cache;
/// Light in the place of what rays would find, while they find nothing.
pub mod estimate;
pub mod shader_links;
pub mod shader_replace;
pub mod sharpen;
mod memory;
mod shadow;
mod safecopy;
mod staging;
#[cfg(feature = "diagnostics")]
mod nullviews;
#[cfg(feature = "diagnostics")]
mod skinstat;
pub mod signature;
pub mod texevents;
pub mod texture_policy;
#[cfg(feature = "diagnostics")]
mod pickwatch;
#[cfg(feature = "diagnostics")]
mod texlevels;
mod texture;
mod titleviews;
mod planes;
pub mod cutlog;
mod kernelcalls;
mod depthmem;
mod tickhold;
mod stall;
mod busythreads;
#[cfg(feature = "diagnostics")]
pub use stall::ticks;
pub(crate) mod stream6;
pub mod streamed;
#[allow(dead_code)]
pub(crate) mod keptagain;
#[allow(dead_code)]
mod t4;
pub mod tablefill;
#[allow(dead_code)]
pub(crate) mod uber_dump;
#[allow(dead_code)]
pub(crate) mod uber_guard;
#[allow(dead_code)]
pub(crate) mod uber_spec;
#[allow(dead_code)]
pub(crate) mod untile_sw4kb;
#[allow(dead_code)]
pub(crate) mod viking_drop;
mod vmcalls;
#[allow(dead_code)]
pub(crate) mod w4;
mod watch;
pub mod wcheap;
pub mod wcdemand;
#[cfg(feature = "diagnostics")]
mod writers;

pub use draw::world_drawn_for;
pub use host::{
    DeviceAhead, alt_enter, ask_display_mode, closes_game_window, display_mode_status, make_device_ahead,
    is_blackwell_adapter, mesh_shader_support, on_background_thread, on_wine,
    on_every_report, on_failure, on_frame_thread, on_report, on_window_gone, on_window_input,
    require_gameplay_device, set_frame_threads, window_input,
};
pub use hostmem::title_wc_heap;
pub use titleviews::title_memory_view;
/// For the runtime's changes of mapping (`larp-hle` xmem): `f`, a call
/// that maps (`unmap` false) or takes away (true) a view of title memory,
/// timed with our own memory-map calls in diagnostics builds.
pub fn mapping_call<T>(unmap: bool, f: impl FnOnce() -> T) -> T {
    let _zone = if unmap {
        larp_tracy::zone!("title memory: unmap a view")
    } else {
        larp_tracy::zone!("title memory: map a view")
    };
    vmcalls::timed(f, |_| if unmap { vmcalls::Vm::Unmap } else { vmcalls::Vm::Map })
}
/// The runtime's memory-map calls other than mapping a view into a
/// placeholder and taking one away ([`mapping_call`]).
#[derive(Clone, Copy)]
pub enum MappingCall {
    /// Splitting a placeholder around a range before mapping a view there,
    /// or joining the placeholders a range lies over.
    Split,
}
/// For the runtime's other memory-map calls: `f`, a call of kind `kind`,
/// timed with our own memory-map calls in diagnostics builds; `ok` says
/// whether it did what it was asked (a split that failed is counted apart).
pub fn mapping_call_of<T>(kind: MappingCall, f: impl FnOnce() -> T, ok: impl FnOnce(&T) -> bool) -> T {
    let _zone = match kind {
        MappingCall::Split => larp_tracy::zone!("title memory: split a placeholder"),
    };
    vmcalls::timed(f, |r| match kind {
        MappingCall::Split if ok(r) => vmcalls::Vm::Split,
        MappingCall::Split => vmcalls::Vm::SplitFailed,
    })
}
/// Diagnostics, for the runtime's changes of mapping: counts `n` under
/// `what` (0 scattered mappings, 1 their pages, 2 their runs of addresses
/// that follow one another, 3 pages mapped where they are shown already,
/// 4 placeholder splits not made as the range was known to be one
/// placeholder, 5 of those mappings failing all the same).
pub fn mapping_note(what: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_note(what, n);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (what, n);
}
/// Where a change of title memory's mapping comes from ([`mapping_change`]).
#[derive(Clone, Copy)]
pub enum MappingOrigin {
    /// `XMemMapPhysicalPages` called by `XMemMapPhysicalPagesScatter`, page
    /// by page.
    Scatter,
    /// `XMemMapPhysicalPages` called by the title, returning to `at`; the
    /// title's image is at `image` (0 unknown).
    Title { at: usize, image: usize },
}
/// Diagnostics: one change of title memory's mapping from `origin`, mapping
/// (`map`) or clearing `pages` pages.
pub fn mapping_change(origin: MappingOrigin, map: bool, pages: u64) {
    #[cfg(feature = "diagnostics")]
    vmcalls::mapping_change(origin, map, pages);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (origin, map, pages);
}
pub use watch::{
    ViewShort, kernel_write_begins, kernel_wrote, title_memory_reading, title_memory_remapped,
    title_memory_remapping,
    title_memory_view_again, title_memory_view_call, title_memory_view_cut, title_memory_view_short,
};

fn enabled_by_default(name: &str) -> bool {
    !std::env::var(name).is_ok_and(|value| {
        let value = value.trim();
        value == "0" || value.eq_ignore_ascii_case("off")
    })
}

/// A default-on runtime optimization: on unless `name` is `0`, `off`, `false`
/// or `no`. Callers cache it at their call site.
pub(crate) fn optimization(name: &str) -> bool {
    std::env::var(name).map_or(true, |v| !matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// Counts one more failure of a kind in `times`. Its number when it is one
/// to say, the 1st, 2nd, 4th, 8th ...: a log then tells how often it
/// happened with a few lines.
pub(crate) fn nth_said(times: &std::sync::atomic::AtomicU64) -> Option<u64> {
    let nth = times.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    nth.is_power_of_two().then_some(nth)
}

#[cfg(test)]
#[test]
fn a_failure_is_said_at_each_doubling_of_its_count() {
    let times = std::sync::atomic::AtomicU64::new(0);
    let said: Vec<u64> = (0..20).filter_map(|_| nth_said(&times)).collect();
    assert_eq!(said, [1, 2, 4, 8, 16]);
}
