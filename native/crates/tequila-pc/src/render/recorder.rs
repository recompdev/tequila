//! What a context of the engine draws and dispatches, recorded into lists of ours (`docs/PC_RENDER.md`, "The recorder").
//!
//! One recorder for each context of the engine, used by the thread that has the context. At a draw it reads the state passes stored in the
//! context ([`super::engine`]), compares it with what its list has, and sets what differs. The engine's bits say only which of its tables
//! changed; everything else is read again each time, so nothing can be forgotten because a bit was missed.
//! `LARP_PC_RECORDER_STATE_DEDUP=0` replays the list's setters for every draw and dispatch, including root arguments.
//! `LARP_PC_GBUFFER_FAST=0` puts a draw's own table together without asking memory for what it names first ([`super::gbuffer_fast`]).
//! `LARP_PC_RECORD_OPT=0` uses the general descriptor walk for transient tables and searches each entry's overlap copies separately.
//! `LARP_PC_RECORDER_OPT=0` restores the general transient word walk, indirect address queries and locked padding diagnostics.
//! `LARP_PC_RECORDER_V2=0` restores the original flag, target, table and root argument walks.
//!
//! **Lists.** A list of ours is one of the things a list of the engine's has its queue do (its *token*: the engine goes on taking, closing and
//! publishing those; [`super::submit`]). Before the engine puts a wait or a write into its list, ours is ended ([`Recorder::end`]): what is
//! drawn then comes behind it, in the next one.
//!
//! **Tables.** A program's word for a table says where the words of its entries lie ([`super::views`]). A ready table of the engine's is a
//! run of persistent records, whose words are always there. One the engine would put together for the draw becomes a run of words of ours:
//! the slot of each persistent view, the short address of constants and raw bytes in the engine's arena, and a slot of the ring for the few
//! other views made for one draw.
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::panic::Location;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Acquire, Ordering::Relaxed, Ordering::Release};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::ends::Ends;
use super::engine::{self, Engine, Pipe, Roots, at, block};
use super::fast::Map;
use super::kept::Kept;
use super::clock;
use super::crash;
use super::layouts::{self, Bound, Range, Tracker, Writes};
use super::list_bias;
use super::listing;
use super::map_resolution;
use super::overlap::{self, By, Touch};
use super::pipelines::{Made, Rectangles};
use super::parts::{self, PART, Parts};
use super::plan::{Plan, Run, Source, StagePlan, WordsAt};
use super::programs::{Program, Programs};
use super::rays::Rays;
use super::raw;
use super::raw_seen;
use super::raw_shadows::{self, Does};
use super::shading_rate;
use super::pack;
use super::rr;
use super::records::{self, Says, Words};
use super::resources::{self, Name, What};
use super::slow;
use super::space::{Space, Wants};
use super::targets::Targets;
use super::textures::{COMPUTE, Shape, Tex, Textures};
use super::waits::{self, Wait};
use super::{trail, work};
use super::vipt;
use super::views::{Blocks, DrawViews, Mapped, NULL, SYSTEM, TITLE, Views, WORDS, copy_spans, short_word};
use crate::d3d::err;
use crate::title::get;

/// A piece of the tables' buffer a recorder writes words and constants to.
const PIECE: u64 = 64 << 10;
/// Zeros that stand for constants and raw bytes nobody bound.
const NOTHING: u64 = 1 << 20;
/// No slot, no place, no value.
const NONE: u32 = u32::MAX;
const PADDED_CONSTANTS: &str = "constants that are read past their end";
const EXAMPLES: u64 = 6;
/// Looks at a pipeline object the engine is making that only yield, before the thread sleeps between them.
const PIPELINE_YIELDS: u32 = 16;
const PIPELINE_NAP: Duration = Duration::from_micros(100);
/// A wait longer than this is said, at most once in [`PIPELINE_SAID_EVERY`].
const PIPELINE_SLOW: Duration = Duration::from_millis(5);
const PIPELINE_SAID_EVERY: Duration = Duration::from_secs(5);

/// The engine's layout of what shaders write.
const WRITTEN: u32 = 3;
/// The pixel program of the distant windows' lights (`PS_DistantWindowEmissivesDeferred`), whose draws the card counts.
const WINDOWS: u64 = 0xa09d_cf11_2c93_45a7;

/// Programs that paint ground tiles / composite skins and pack them into block-compressed textures, plus the two cloth-on-skin passes.
const PAINTS_A_TILE: u64 = 0x7684_dd77_8f02_c82f;
const MAKES_BLOCKS: [u64; 8] = [
    0x829c_b781_768e_05c0,
    0x542c_f11d_9113_c8ad,
    0x4e29_6b18_85c3_7b29,
    0x9598_8cc1_e16f_1d89,
    0xa2fb_d6dd_5d79_1513,
    0xba2e_a928_faff_d2b0,
    0x6c41_60ea_b4a5_73bb,
    0xdc33_a831_d92a_ddd1,
];

/// Tile/skin creation steps reuse the same scratch textures without explicit engine barriers between paint, pack, and copy.
fn waits_for_blocks([compute, _, pixel]: [Option<u64>; 3], dispatch: bool) -> bool {
    if dispatch { compute.is_some_and(|hash| MAKES_BLOCKS.contains(&hash)) } else { pixel == Some(PAINTS_A_TILE) }
}

// VK #4360. Only the indirect window mask reads both the culler's arguments and its visible windows.
fn window_fence(pixel: Option<u64>, enabled: impl FnOnce() -> bool) -> bool {
    pixel == Some(WINDOWS) && enabled()
}

fn window_fence_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_WINDOW_FENCE"))
}

/// The cutter reads the counts as a compute SRV before ExecuteIndirect. The trace
/// also reads the culled tiles. Waits::add folds this into a covering title barrier.
const LAMP_TILES: Wait = Wait {
    sync: [D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32, (D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 | D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0) as u32],
    access: [D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 as u32, (D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0 | D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0) as u32],
};

fn lamp_fence_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_LAMP_TILE_FENCE"))
}

/// The helper dispatches read title buffers outside the ordinary argument walk.
fn track_helper_reads() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_TRACK_HELPER_READS"))
}

/// Bytes that are written down of what a program that is looked at reads.
const LOOKED: u64 = 4096;
/// Entries of a table whose layout does not say how many it has.
const UNSAID: u32 = 64;

/// A list of ours that is being recorded.
pub(crate) struct Open {
    pub(crate) list: ID3D12GraphicsCommandList7,
    /// Whatever the lists' keeper wants to know it by.
    pub(crate) number: usize,
    /// Its number in a frame that is written down ([`listing`]).
    pub(crate) name: u64,
    /// The kinds of its work, while the card's time is taken ([`clock`]).
    pub(crate) marks: Vec<u64>,
    /// What its markers stand for, while the runtime keeps its commands ([`crash`]).
    pub(crate) crumbs: Vec<String>,
    /// The list it goes on from, which has to run right in front of it (its name; 0: none), and whether another goes on from it. (For builds beside the
    /// graphics queue, and for rows that go behind a word: the list that wrote what they read.)
    pub(crate) behind: u64,
    pub(crate) leads: Option<Box<super::layouts::Split>>,
    /// It reads or changes structures for rays: builds beside the graphics queue have to be through.
    pub(crate) traces: bool,
    /// A BESIDE producer, or a consumer on a graphics or engine compute queue.
    pub(crate) vipt_paths: bool,
    pub(crate) reads_vipt_paths: bool,
    /// What it reads and writes, while somebody asks ([`super::overlap`]).
    pub(crate) touch: Option<Box<Touch>>,
    /// What the card needs until it is through with the list, and nobody after that.
    pub(crate) holds: Vec<super::shelf::Room>,
}

impl Open {
    pub(crate) fn new(list: ID3D12GraphicsCommandList7, number: usize) -> Self {
        Self {
            list,
            number,
            name: 0,
            marks: Vec::new(),
            crumbs: Vec::new(),
            behind: 0,
            leads: None,
            traces: false,
            vipt_paths: false,
            reads_vipt_paths: false,
            touch: None,
            holds: Vec::new(),
        }
    }
}

/// Borrow the open list at the actual command, after any &mut Recorder work.
/// An explicit list is used by proof/transfer callers and the opt-out path.
type Commands<'a> = Option<&'a ID3D12GraphicsCommandList7>;

#[inline(always)]
fn commands<'a>(open: &'a Option<Open>, explicit: Commands<'a>) -> Commands<'a> {
    explicit.or_else(|| open.as_ref().map(|o| &o.list)).or_else(missing_list)
}

#[cold]
fn missing_list<T>() -> Option<T> {
    tracing::warn!("PC renderer: command requested without an open list");
    None
}

// Tests observe the real command stream at the call sites, including the setter
// names and order. In a player this expands to just the D3D12 call.
macro_rules! state_call {
    ($list:expr, $method:ident($($arg:expr),* $(,)?)) => {{
        #[cfg(test)]
        tests::emitted(stringify!($method));
        $list.$method($($arg),*)
    }};
}

/// Whether lists for graphics begin without a wait for everything, as the one before ended with one, and textures stay where they are over a split of
/// the engine's list. (`LARP_PC_RENDER_LEAN_LISTS=0`: neither.)
fn lean() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_RENDER_LEAN_LISTS").as_deref() != Ok("0"))
}

pub(super) fn opt2() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RECORDER_OPT2"))
}

#[inline]
fn prefetch_views_word(value: Option<&str>) -> bool {
    super::dlss_inputs::unless_off(value)
}

#[inline]
fn is_non_persistent_view_record(record: u64, persistent: u64) -> bool {
    record != 0 && record.wrapping_sub(persistent) / 32 >= u64::from(TITLE)
}

const GI_RESOLVE: u64 = 0x34fb_51b8_a031_2e82;

/// Only these verified DXIL binaries have been checked for the unconditional bounds test ahead of *all* stores.
/// Check the DXBC digest and the thread counts in PSVRuntimeInfo2 (as in parts::group).
fn shipped_resolve(code: &[u8]) -> bool {
    const DIGESTS: [[u8; 16]; 2] = [
        0x989c4f82_dafe26d3_63f92ad7_49a404ab_u128.to_be_bytes(), // shipped render.pack form 83
        0x3a62975e_3f5b4444_ba3872b2_c6dab976_u128.to_be_bytes(), // verified Ada override (b66c1b87)
    ];
    if code.get(..4) != Some(b"DXBC") || !DIGESTS.iter().any(|d| code.get(4..20) == Some(d.as_slice())) {
        return false;
    }
    let word = |at: usize| Some(u32::from_le_bytes(code.get(at..at + 4)?.try_into().ok()?));
    let Some(count) = word(28) else { return false };
    let Some(offsets) = code.get(32..32 + count as usize * 4) else { return false };
    offsets.as_chunks::<4>().0.iter().any(|&bytes| {
        let at = u32::from_le_bytes(bytes) as usize;
        code.get(at..at + 4) == Some(b"PSV0")
            && word(at + 4).is_some_and(|size| size >= 52)
            && word(at + 8).is_some_and(|size| size >= 48)
            && [word(at + 48), word(at + 52), word(at + 56)] == [Some(8), Some(8), Some(1)]
    })
}

/// b128, space1, float4 at +16. The replacement tests SV_DispatchThreadID.xy against these dimensions
/// before looking at history. The translation's original dispatch must cover exactly this picture.
fn resolve_rows([x, y, z]: [u32; 3], size: [f32; 2]) -> Option<u32> {
    if z != 1 || !size.iter().all(|&v| (1.0..=D3D12_REQ_TEXTURE2D_U_OR_V_DIMENSION as f32).contains(&v) && v.fract() == 0.0) {
        return None;
    }
    let [width, height] = size.map(|v| v as u32);
    let rows = height.div_ceil(8);
    (x == width.div_ceil(8) && y == height.div_ceil(4) && rows < y).then_some(rows)
}

/// Adds up how many pixels are how bright, for the exposure.
const EXPOSURE_SUMS: u64 = 0x214c_ae4f_6e1e_f745;

/// Whether that is this program. The one in front of it (`d511f57ab09c0a90`) empties the histogram, and the engine says no wait between them: a card that
/// runs both at once empties it behind the sums, and with nothing in it the exposure rises to its end. The picture is white all over then (tried with
/// the sums left out). Whether that is the glare some players have in Series S is not known. As in Tequila (`EXPOSURE_HISTOGRAM_SUMS` in
/// `crates/larp-gpu/src/draw.rs`, after larp-more-better v0.6.1); the switch is the same (`LARP_EXPOSURE_UAV_BARRIER=0`: as the engine has it).
pub(super) fn sums_exposure(program: Option<u64>) -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    program == Some(EXPOSURE_SUMS)
        && *ON.get_or_init(|| !std::env::var("LARP_EXPOSURE_UAV_BARRIER").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false")))
}

/// What the engine says of textures' states and of memory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Said {
    /// It wants a texture in a state for the first time in its segment (`written`: shaders write it).
    First { object: usize, range: [u16; 3], written: bool },
    /// A barrier: what waits for what, the layouts before and after, the texture, the part.
    Texture { sync: [u32; 2], access: [u32; 2], layouts: [u32; 2], object: usize, sub: [u32; 6] },
    /// The same for a buffer.
    Memory { sync: [u32; 2], access: [u32; 2] },
    /// What nobody knows: all memory.
    Everything,
}

/// What the engine says outside a draw or dispatch of ours, from inside functions of its own that a recorder calls or that call one: it is
/// written down here, and the recorder reads it before the next thing it records.
#[derive(Default)]
pub(crate) struct Inbox(Mutex<Vec<Said>>, AtomicBool);

impl Inbox {
    pub(crate) fn put(&self, said: impl IntoIterator<Item = Said>) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).extend(said);
        self.1.store(true, Release);
    }
    fn take(&self) -> Vec<Said> {
        if self.1.swap(false, Acquire) { std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner())) } else { Vec::new() }
    }

    /// Most draws have no messages. Leave the flag alone then, and trade empty storage for the messages otherwise.
    fn take_into(&self, empty: &mut Vec<Said>) {
        debug_assert!(empty.is_empty());
        if self.1.load(Acquire) && self.1.swap(false, Acquire) {
            std::mem::swap(empty, &mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        }
    }
}

/// The barriers that wait in the engine's block at `b`; they are taken out of it.
///
/// # Safety
/// `b` is a block of a context of the engine's, on the thread that records into it.
pub(crate) unsafe fn waiting(b: usize) -> Vec<Said> {
    let mut said = Vec::new();
    // SAFETY: the caller's.
    unsafe { append_waiting(b, &mut said) };
    said
}

/// Appends the context's records after any earlier messages. As safe as [`waiting`].
pub(super) unsafe fn append_waiting(b: usize, said: &mut Vec<Said>) {
    // SAFETY: the caller's; groups and records as the engine wrote them ([`block`]).
    unsafe {
        let groups = get::<u32>(b + block::GROUP_COUNT);
        if groups == 0 {
            return;
        }
        for g in 0..groups as usize {
            let group = b + block::GROUPS + 16 * g;
            let (kind, count, records) = (get::<u32>(group), get::<u32>(group + 4), get::<usize>(group + 8));
            let len = match kind {
                1 if records != 0 => 64,
                2 if records != 0 => 40,
                _ => {
                    said.push(Said::Everything);
                    continue;
                }
            };
            said.extend((0..count as usize).map(|i| {
                let record = records + len * i;
                let (sync, access) = (get(record), get(record + 8));
                if kind == 2 {
                    return Said::Memory { sync, access };
                }
                Said::Texture { sync, access, layouts: get(record + 16), object: get(record + 24), sub: get(record + 32) }
            }));
        }
        ((b + block::GROUP_COUNT) as *mut [u64; 2]).write([0; 2]);
        ((b + block::GROUP_ROOM) as *mut u64).write(0);
    }
}

/// Who keeps our lists and runs them in the engine's order ([`super::submit`]).
pub(crate) trait Lists: Send + Sync {
    /// `compute`: for the context of a compute queue.
    fn open(&self, compute: bool) -> Result<Open, String>;
    /// The list is closed and runs in front of the engine's list `token`.
    fn send(&self, open: Open, token: usize);
    /// Whether there is a queue for builds beside the graphics queue.
    fn beside(&self) -> bool {
        false
    }
    /// The list is closed and runs on that queue, behind what was sent for the engine's list `token` so far.
    fn send_beside(&self, open: Open, token: usize) {
        let _ = token;
        self.waste(open);
    }
    /// The list is closed and runs on a queue for dispatches behind all that was sent for the engine's list `token` so far. What is sent after it, up to
    /// the present, runs on the window's queue behind it, and what comes after the present does not wait for either ([`super::overlap`]).
    fn send_alone(&self, open: Open, token: usize) {
        let _ = token;
        self.waste(open);
    }
    /// The list is closed and runs behind the word that is written next in the engine's list `token`: nobody on the card waits for it. (Where there
    /// are no words: right behind what was sent before.)
    fn send_late(&self, open: Open, token: usize) {
        self.send(open, token);
    }
    /// Nothing in it is worth running.
    fn waste(&self, open: Open);
    /// Runs `f` when there is no list that was begun and that the card is not through with; none is begun meanwhile. An error: it did not come to
    /// that soon; so many were not sent yet, and so many the card had.
    fn still(&self, f: &mut dyn FnMut()) -> Result<(), [usize; 2]>;
    /// Whether the card is through with every list that was begun before `when`, and none of those is still being recorded.
    fn through(&self, when: Instant) -> bool;
}

/// Everything recorders share.
pub(crate) struct Renderer {
    pub(crate) device: ID3D12Device,
    pub(crate) engine: Engine,
    pub(crate) space: Arc<Space>,
    pub(crate) buffers: Arc<super::buffers::Buffers>,
    pub(crate) textures: Arc<Textures>,
    pub(crate) views: Arc<Views>,
    /// Pieces of the tables' buffer behind the persistent words.
    pieces: Blocks,
    pub(crate) programs: Programs,
    trim_34fb: bool,
    fast: bool,
    word_scratch: bool,
    word_scan: bool,
    run_mask: bool,
    inline_runs: bool,
    batch_copy: bool,
    fast_lookup: bool,
    source_cache: bool,
    ready_runs: bool,
    single_decode: bool,
    clear_scratch: bool,
    copy_overwrite: bool,
    prefetch_views: bool,
    pub(crate) lists: Arc<dyn Lists>,
    pub(crate) ends: Ends,
    uploads: Uploads,
    queries: Queries,
    /// Indirect arguments: draws, indexed draws, dispatches, mesh draws.
    signatures: [ID3D12CommandSignature; 4],
    parts: Parts,
    pub(super) shelf: super::shelf::Shelf,
    pub(super) nothing: Mapped,
    pub(crate) kept: Kept,
    pub(crate) rays: Rays,
    estimate: Estimate,
    pub(crate) counts: Counts,
    pub(super) ready_written: super::hooks::Ready,
    whys: Mutex<HashMap<String, u64>>,
    padded_constants: AtomicU64,
}

/// Makes the numbers since the start ([`Counts`], for all recorders) and those a recorder has counted since it gave its own in ([`Tally`]). A line
/// of the processor's cache that several threads write costs each of them more than the work that is counted there.
macro_rules! counts {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        /// Since the start.
        #[derive(Default)]
        pub(crate) struct Counts {
            $($(#[$doc])* pub(crate) $name: AtomicU64,)*
        }

        #[derive(Default)]
        pub(crate) struct Tally {
            $($name: u64,)*
        }

        impl Counts {
            fn take(&self, tally: &mut Tally) {
                let t = std::mem::take(tally);
                $(if t.$name != 0 {
                    self.$name.fetch_add(t.$name, Relaxed);
                })*
            }
        }
    };
}

counts! {
    /// Calls with barriers, the layouts they change, and of those what a list began with and what copies did.
    barriers,
    changes,
    entered,
    handed,
    draws,
    dispatches,
    trimmed_34fb,
    indirect,
    /// Dispatches that went to the card in parts ([`super::parts`]).
    in_parts,
    clears,
    /// Those of a depth or stencil through a view that only tests it: nothing is cleared.
    kept,
    copies,
    lists,
    wasted,
    /// Left out: no target or no program (those the engine has not made a pipeline for yet: it leaves them out too), a quad mask that
    /// leaves nothing.
    left_out,
    not_made,
    masked,
    /// Tables put together for a draw, their words, and ready ones that needed words of their own.
    tables,
    table_words,
    ready_copied,
    /// Tables the engine has made itself, bound anew.
    ready,
    runs,
    runs_kept,
    /// Those that lie in a row already, and those another draw of the frame had copied.
    runs_in_place,
    runs_again,
    /// Entries of ready tables the engine has written.
    ready_written,
    /// Constants copied for a list, and their bytes.
    beside,
    beside_bytes,
    /// Bindings that reach into spilled heaps, and how many of their bytes lie there (bound, not necessarily read).
    spill_binds,
    spill_bound_bytes,
}

impl Renderer {
    #[expect(clippy::too_many_arguments, reason = "the parts it is made of")]
    pub(crate) fn new(
        device: &ID3D12Device,
        engine: Engine,
        space: Arc<Space>,
        textures: Arc<Textures>,
        views: Arc<Views>,
        programs: Programs,
        lists: Arc<dyn Lists>,
    ) -> Result<Renderer, String> {
        let signature = |kind, stride| {
            let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: kind, ..Default::default() };
            let desc = D3D12_COMMAND_SIGNATURE_DESC { ByteStride: stride, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 };
            let mut s: Option<ID3D12CommandSignature> = None;
            // SAFETY: the description lives for the call.
            unsafe { device.CreateCommandSignature(&desc, None, &mut s) }.map_err(err("an indirect signature"))?;
            s.ok_or_else(|| "no indirect signature".to_owned())
        };
        let of = Arc::downgrade(&views);
        textures.on_birth(Box::new(move |object| {
            if let Some(views) = of.upgrade() {
                views.born(object);
            }
        }));
        let of = Arc::downgrade(&views);
        textures.on_rest(Box::new(move |object| {
            if let Some(views) = of.upgrade() {
                views.rested(object);
            }
        }));
        let of = Arc::downgrade(&space);
        textures.on_leaving(Box::new(move |address, len| {
            if let Some(space) = of.upgrade() {
                space.no_longer(address, len);
            }
        }));
        let of = Arc::downgrade(&views);
        textures.on_twins(Box::new(move |object| {
            if let Some(views) = of.upgrade() {
                views.twins_turned(object);
            }
        }));
        let of = Arc::downgrade(&views);
        textures.on_outlived(Box::new(move |these| of.upgrade().map_or(0, |views| views.outlived(these))));
        let (of, all) = (Arc::downgrade(&views), lists.clone());
        textures.on_want_of_room(Box::new(move |these| {
            all.still(&mut || {
                if let Some(views) = of.upgrade() {
                    views.let_go_of(these);
                }
            })
        }));
        let rays = Rays::new(device, space.mapper())?;
        let of = Arc::downgrade(&views);
        rays.on_change(Box::new(move |change| {
            if let Some(views) = of.upgrade() {
                views.structure_changed(change);
            }
        }));
        let fast_lookup = super::dlss_inputs::says("LARP_PC_REC_FAST_LOOKUP");
        let inline = std::env::var("LARP_PC_REC_INLINE_RUN").or_else(|_| std::env::var("LARP_PC_RECORDER_INLINE_RUNS"));
        Ok(Renderer {
            signatures: [
                signature(D3D12_INDIRECT_ARGUMENT_TYPE_DRAW, 16)?,
                signature(D3D12_INDIRECT_ARGUMENT_TYPE_DRAW_INDEXED, 20)?,
                signature(D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, 12)?,
                signature(D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH_MESH, 12)?,
            ],
            pieces: Blocks::new((views.tables.bytes - WORDS) / PIECE),
            nothing: Mapped::new(device, NOTHING)?,
            kept: Kept::new(space.clone()),
            buffers: Arc::new(super::hooks::buffers(space.clone())),
            rays,
            estimate: Estimate::default(),
            parts: Parts::new(device)?,
            shelf: Default::default(),
            uploads: Uploads::new(device),
            queries: Queries::default(),
            device: device.clone(),
            engine,
            space,
            textures,
            views,
            programs,
            trim_34fb: prove::take_trim_34fb(),
            fast: super::dlss_inputs::says("LARP_PC_RECORDER_FAST"),
            word_scratch: super::dlss_inputs::says("LARP_PC_RECORDER_WORD_SCRATCH"),
            word_scan: super::dlss_inputs::says("LARP_PC_RECORDER_WORD_SCAN"),
            run_mask: super::dlss_inputs::says("LARP_PC_REC_RUN_MASK"),
            inline_runs: super::dlss_inputs::unless_off(inline.as_deref().ok()),
            batch_copy: super::dlss_inputs::says("LARP_PC_REC_BATCH_COPY"),
            fast_lookup,
            source_cache: fast_lookup && super::dlss_inputs::says("LARP_PC_REC_SOURCE_CACHE"),
            ready_runs: fast_lookup && super::dlss_inputs::says("LARP_PC_REC_READY_RUNS"),
            single_decode: fast_lookup && super::dlss_inputs::says("LARP_PC_REC_SINGLE_DECODE"),
            clear_scratch: super::dlss_inputs::says("LARP_PC_RENDER_CLEAR_SCRATCH"),
            copy_overwrite: super::dlss_inputs::says("LARP_PC_RENDER_COPY_OVERWRITE"),
            prefetch_views: prefetch_views_word(std::env::var("LARP_PC_PREFETCH_VIEWS").ok().as_deref()),
            lists,
            ends: Ends::default(),
            counts: Counts::default(),
            ready_written: Default::default(),
            whys: Mutex::default(),
            padded_constants: AtomicU64::new(0),
        })
    }

    /// The texture of an object, if something was done with it so far or is now (`written`: shaders are to write it).
    pub(crate) fn texture(&self, object: usize, written: bool) -> Option<Arc<Tex>> {
        let there = self.textures.get(object);
        if !written {
            return there;
        }
        let tex = match there {
            Some(tex) => tex,
            None => match resources::what(object) {
                Some(What::Texture { desc, .. }) if Shape::of(&desc).drawn() => self.textures.of(object, &desc)?,
                _ => return None,
            },
        };
        self.textures.to_write(object, &tex);
        Some(tex)
    }

    /// The texture of the API object `object` is one the card writes: what is in it is in ours, and not in the title's memory.
    pub(crate) fn draws(&self, object: usize) -> bool {
        let drawn = || matches!(resources::what(object), Some(What::Texture { desc, .. }) if Shape::of(&desc).drawn());
        match self.textures.get(object) {
            Some(t) => !t.depth() && t.title.samples == 1,
            None => drawn(),
        }
    }

    /// Counts why something was not drawn, or not as the engine wants it.
    #[cold]
    pub(crate) fn why(&self, why: &str) {
        self.count_why(why);
    }

    #[cold]
    fn count_why(&self, why: &str) -> u64 {
        let mut n = self.whys.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = n.get_mut(why) {
            *c += 1;
            return *c;
        } else if n.len() < 200 {
            tracing::warn!(why, "PC renderer: something is not drawn as the engine wants it (counted from here on)");
            n.insert(why.to_owned(), 1);
        }
        1
    }

    /// The same, and says the first few whole.
    #[cold]
    pub(crate) fn why_of(&self, why: &str, what: impl FnOnce() -> String) {
        // Format examples after dropping the lock. Looking up a record can itself report a warning.
        if self.count_why(why) <= EXAMPLES {
            tracing::info!(what = what(), why, "PC renderer: for example");
        }
    }

    /// The bytes at a title address as the card has them now, for people: 16 a line, as words and as numbers.
    fn bytes_at(&self, address: u64, len: u64) -> String {
        let len = len.min(LOOKED) & !3;
        let mut words = vec![0u32; (len / 4) as usize];
        // SAFETY: the room is that large. (Somebody may write the bytes meanwhile: they are for people to look at.)
        if !unsafe { self.space.read(address, words.as_mut_ptr().cast(), len) } {
            return "  no memory\n".into();
        }
        let mut text = String::new();
        for (i, row) in words.chunks(4).enumerate() {
            let hex: Vec<String> = row.iter().map(|w| format!("{w:08x}")).collect();
            let numbers: Vec<String> = row.iter().map(|&w| format!("{:.6e}", f32::from_bits(w))).collect();
            text.push_str(&format!("  {:4x}: {} | {}\n", 16 * i, hex.join(" "), numbers.join(" ")));
        }
        text
    }

    /// What a view's record says, for people.
    ///
    /// # Safety
    /// A record of the engine's, or 0.
    pub(crate) unsafe fn of_record(&self, record: u64) -> String {
        if record == 0 {
            return "-".into();
        }
        let of = |resource: Name| match resource.what() {
            Some(What::Buffer { address, bytes }) => format!("buffer {:#x}+{bytes:#x}", self.space.title_address(address)),
            Some(What::Texture { desc, .. }) => match self.textures.get(resource.object) {
                Some(t) => format!("tex{}", t.id),
                None => format!("file({}x{} format {})", desc[4], desc[6], desc[8]),
            },
            None => format!("nobody's {:#x}", resource.object),
        };
        // SAFETY: the caller's.
        unsafe {
            match self.views.read(record) {
                Some(Says::Constant { address, size }) => format!("{:#x}+{size:#x}", self.space.title_address(address)),
                Some(Says::Shader { resource, desc } | Says::Unordered { resource, desc }) => {
                    let words = desc.filter(|d| d[1] == 1 || self.textures.get(resource.object).is_none());
                    of(resource) + &words.map_or(String::new(), |d| format!("{d:x?}").replace(", ", ","))
                }
                Some(Says::Placed { resource, desc, .. }) => {
                    let address = u64::from(desc[10]) | u64::from(desc[11]) << 32;
                    let ours = || {
                        let object = self.textures.target_at(address).or_else(|| self.textures.copied_at(address))?;
                        self.textures.get(object).map(|t| format!("tex{}", t.id))
                    };
                    match ours().filter(|_| resource[0] != D3D12_RESOURCE_DIMENSION_BUFFER.0 as u32) {
                        Some(tex) => format!("{tex}@{address:#x}[{:x},{:x}]", desc[0], desc[1]),
                        None => format!("placed({}x{},f{},{address:#x})", resource[4], resource[6], desc[0]),
                    }
                }
                None => format!("nothing{:x?}", get::<[u32; 8]>(record as usize)).replace(", ", ","),
            }
        }
    }

    /// The engine ended a frame. What is given back by the number of frames goes on if it counts ([`super::ends`]).
    pub(crate) fn frame(&self) {
        super::card::look();
        super::pressure::frame();
        vipt::frame(self);
        if !self.ends.frame(Instant::now(), |when| self.lists.through(when)) {
            return;
        }
        self.pieces.frame();
        self.kept.frame();
        self.uploads.frame();
        self.space.frame();
        self.textures.frame();
        self.views.frame();
        self.rays.frame();
    }

    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let n = |v: &AtomicU64| v.load(Relaxed);
        let mut whys: Vec<(String, u64)> = self.whys.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(k, v)| (k.clone(), *v)).collect();
        if let Some((_, count)) = whys.iter_mut().find(|(why, _)| why == PADDED_CONSTANTS) {
            *count += n(&self.padded_constants).saturating_sub(EXAMPLES);
        }
        whys.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
        whys.truncate(16);
        let spilled = match n(&c.spill_binds) {
            0 => String::new(),
            binds => format!("; {binds} spilled binds ({} MiB bound, not bus reads)", n(&c.spill_bound_bytes) >> 20),
        };
        format!(
            "recorded: {} draws, {} dispatches ({} of both with arguments of the card's; {} dispatches in parts), {} clears ({} of a depth that is only tested: kept), {} copies in {} lists ({} with nothing in them); left out {} ({} of them because the engine has no pipeline for them yet) and {} by \
             their quad mask; {} tables of {} words, {} ready ones ({} copied); {} runs of views copied, {} kept, {} in place, {} copied before in the frame; {} entries of ready tables written; {} constants copied for a list ({} KiB); pieces: at most {} a frame, {} too \
             many; {whys:?}",
            n(&c.draws),
            n(&c.dispatches),
            n(&c.indirect),
            n(&c.in_parts),
            n(&c.clears),
            n(&c.kept),
            n(&c.copies),
            n(&c.lists),
            n(&c.wasted),
            n(&c.left_out),
            n(&c.not_made),
            n(&c.masked),
            n(&c.tables),
            n(&c.table_words),
            n(&c.ready),
            n(&c.ready_copied),
            n(&c.runs),
            n(&c.runs_kept),
            n(&c.runs_in_place),
            n(&c.runs_again),
            n(&c.ready_written) + self.ready_written.total(),
            n(&c.beside),
            n(&c.beside_bytes) >> 10,
            n(&self.pieces.most),
            n(&self.pieces.over),
        ) + &format!(
            "; {} barriers with {} changes of layouts ({} at the beginning of a list, {} by a copy); trimmed_34fb={}",
            n(&c.barriers),
            n(&c.changes),
            n(&c.entered),
            n(&c.handed),
            n(&c.trimmed_34fb)
        ) + &spilled + &self.shelf.line() + &vipt::line()
    }
}

/// What a draw draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Work {
    Vertices { count: u32, instances: u32, first: u32 },
    Indices { count: u32, instances: u32, first: u32, base: i32 },
    Groups { count: u32 },
    /// Arguments the card reads at a title address: of [`Work::Vertices`], [`Work::Indices`] or [`Work::Groups`] (0, 1, 3).
    Indirect { kind: usize, address: u64 },
}

/// How long a copy of `size` bytes of constants is that a program reads up to byte `end` (0: it needs none).
fn padded(size: u32, end: u32) -> u32 {
    if size != 0 && end > size && end <= 0x1_0000 { end.next_multiple_of(256) } else { 0 }
}

/// Where a table's entry leads.
#[derive(Clone, Copy, Debug)]
struct Cell {
    /// The engine's record (0: nobody bound anything and the layout does not say what stands for it).
    record: u64,
    /// Its slot in our heap, or [`NONE`]: a view made for one draw that none was made for yet.
    slot: u32,
    /// The word with its short address, 0 where it has none (persistent records: ask their slot).
    short: u32,
    /// The card's address of its bytes (0: no bytes).
    va: u64,
    /// Aligned CBV address for this list. Raw reads still need the original VA.
    cbv_va: u64,
    /// How many there are, if they are constants (else 0).
    size: u32,
    /// How many there are, if they are no constants and there is no slot.
    len: u32,
    /// Whether `slot`, `short`, `va` and `size` are found out.
    known: bool,
}

const EMPTY: Cell = Cell { record: 0, slot: NULL, short: 0, va: 0, cbv_va: 0, size: 0, len: 0, known: true };

/// The longest view of bytes that a dispatch reads through a view of its own: one row of what the engine keeps for its instances.
const ONE_ROW: u32 = 64;

impl Cell {
    /// The word with the short address of the entry's bytes; 0: it has none, or the program has to have a view.
    ///
    /// A short address says where bytes begin, but not where they end. Behind the end of a view the console reads noughts, and there it is
    /// whatever lies next in memory. The programs that shade what a ray hit read there all the time: the engine gives them a single row, where a
    /// draw has one for each of its instances, and they ask for the row of the instance that was hit. What they found decided whether a prop
    /// in a window was lit or black in that frame. So a row a dispatch reads is a view, which ends where the engine says.
    #[inline]
    fn short_for(&self, dispatch: bool) -> u32 {
        if dispatch && (1..=ONE_ROW).contains(&self.len) && rows_end() { 0 } else { self.short }
    }
}

/// `LARP_PC_ROWS_END=0`: dispatches read such a row by its short address, with whatever lies behind it.
fn rows_end() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PC_ROWS_END").is_ok_and(|v| matches!(v.trim(), "0" | "off")))
}

/// `LARP_PC_RAW_UAV_TWIN=0`: a raw unordered view of a table keeps the typed `R32_UINT` view its record describes.
fn raw_uav_twin() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RAW_UAV_TWIN"))
}

/// The program takes the view for raw bytes and writes them: its record may still describe texels ([`Views::raw_twin`]).
#[inline]
fn wants_raw(v: &super::plan::TableView, unordered: bool) -> bool {
    unordered && v.shape & 0x7f == 11 && raw_uav_twin()
}

/// One of the engine's tables as it is bound now.
#[derive(Default)]
struct Table {
    /// What it was made from: the layout and the ready table's address.
    layout: usize,
    ready: u64,
    dirty: bool,
    /// The slot of the first record of a ready table; [`NONE`]: the cells say what is in it.
    run: u32,
    cells: Vec<Cell>,
    /// A number no other content has (0: there is no table).
    stamp: u64,
    /// First plan whose reads were recorded for this transient stamp, or zero.
    watched: usize,
    /// Words written for it: whether with raw views' shifts, for whose special entries (a plan's address; 0: nobody's), and where.
    words: Vec<(bool, usize, u64)>,
}

// Nerr beef-71 cb9a35b and 19a856a (GPL-3.0-or-later). Build once per draw.
// A slot is a full byte. Preserve Roots::table_at's first match even for duplicate slots.
struct SlotTable<'a> {
    roots: &'a Roots,
    indices: Option<[u8; 64]>,
}

impl<'a> SlotTable<'a> {
    #[inline]
    fn new(roots: &'a Roots, fast: bool) -> Self {
        let indices = fast.then(|| {
            let mut by_slot = [u8::MAX; 64];
            for (i, &(layout, slot)) in roots.tables.iter().enumerate().rev() {
                if layout != 0 && let Some(at) = by_slot.get_mut(usize::from(slot)) {
                    *at = i as u8;
                }
            }
            by_slot
        });
        Self { roots, indices }
    }

    #[inline]
    fn table_at(&self, slot: u8) -> Option<usize> {
        match self.indices.as_ref().and_then(|indices| indices.get(usize::from(slot))) {
            Some(&i) => (i != u8::MAX).then_some(usize::from(i)),
            None => self.roots.table_at(slot),
        }
    }
}

impl Table {
    /// A ready address can change without the title raising a dirty bit.
    #[inline]
    fn current(&self, layout: usize, ready: u64) -> bool {
        !self.dirty && self.stamp != 0 && self.layout == layout && self.ready == ready
    }

    #[inline]
    fn source(&self, enabled: bool) -> u64 {
        // Ready tables can be rewritten in place. Only rebuilt transient tables get a unique stamp.
        if enabled && self.run == NONE { self.stamp } else { 0 }
    }

    #[inline]
    fn place(&self, entry: u32) -> Option<u32> {
        self.run.checked_add(entry).filter(|&place| place < TITLE)
    }
}

/// Both slices are sorted by (table, entry) and already restricted to one table. When
/// walking entries in order, advance past gaps, duplicates and overrides by copies or halves.
#[inline]
fn names_entry(entries: &mut &[(u8, u32)], key: (u8, u32), scan: bool) -> bool {
    if !scan {
        return entries.binary_search(&key).is_ok();
    }
    while let Some((first, rest)) = entries.split_first() {
        if *first >= key {
            return *first == key;
        }
        *entries = rest;
    }
    false
}

/// Copies follow Plan::slot_entries in order. Both consumers visit increasing entries,
/// sometimes skipping a slot. Keep the first match even for duplicate entries.
#[inline]
fn copy_at(copies: &[(u32, u32)], next: &mut usize, entry: u32, scan: bool) -> Option<u32> {
    if !scan {
        return copies.iter().find(|c| c.0 == entry).map(|c| c.1);
    }
    while let Some(&(e, slot)) = copies.get(*next) {
        if e >= entry {
            return (e == entry).then_some(slot);
        }
        *next += 1;
    }
    None
}

/// Plans can be shared between programs and a title slot can move between tables.
/// The run pointer fixes the stage, type of view, and any half-format overrides.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RunKey {
    run: usize,
    stamps: [u64; 4],
    slots: [u8; 4],
    program: u64,
    live_copies: bool,
}

impl RunKey {
    #[inline]
    fn new(run: &Run, roots: &Roots, tables: &[Table; 4], mask: bool, program: Option<u64>, live_copies: bool) -> Self {
        // begin() clears runs along with the list's Touch. Ordinary reads, writes and byte
        // ranges for this program were accumulated on the miss and stay until the list ends.
        // Keep the old miss boundaries for patchable descriptors (Instead and Later).
        let filter = mask && !live_copies && program != Some(overlap::MEASURES);
        let mut slots = [0; 4];
        let stamps = std::array::from_fn(|i| {
            let (layout, slot) = roots.tables[i];
            if filter && (layout == 0 || !run.uses_slot(slot)) {
                return 0;
            }
            slots[i] = slot;
            tables[i].stamp
        });
        Self { run: std::ptr::from_ref(run) as usize, stamps, slots, program: program.unwrap_or(0), live_copies }
    }
}

/// Restrict the ready-only cache to the tables this run actually reads, across all 256 title slots.
#[inline]
fn all_ready(run: &Run, roots: &Roots, tables: &[Table; 4]) -> bool {
    roots.tables.iter().zip(tables).all(|(&(layout, slot), table)| layout == 0 || !run.uses_slot(slot) || table.run != NONE)
}

const INLINE_RUN: usize = 12;

/// A slot is always a real heap index (including NULL). NONE pads short keys without
/// confusing a run with its prefix. Longer runs keep the variable-length key.
#[inline]
fn inline_run(slots: &[u32]) -> Option<[u32; INLINE_RUN]> {
    let mut key = [NONE; INLINE_RUN];
    key.get_mut(..slots.len())?.copy_from_slice(slots);
    Some(key)
}

/// A hit can skip the complete graphics argument walk. Only list-local
/// tables with unique stamps qualify. Persistent tables can change in place,
/// even when the title did not raise a bit. Root constants can change too.
#[derive(Default)]
struct BoundClean {
    plan: usize,
    roots: Roots,
    quad: u32,
    transfers: u64,
    stamps: [u64; 4],
    constants: [(u32, u32); 8],
    len: usize,
}

/// What one kind of root arguments is set to in the list. Keep the signature,
/// validity masks and block keys together ahead of the parameter arrays.
#[repr(C, align(64))]
struct Set {
    signature: usize,
    /// Parameters with a live address or descriptor handle in this signature.
    bound_mask: u64,
    /// Root CBVs currently bound on this list, indexed by signature parameter.
    cbv_mask: u64,
    // Nerr beef-71 cb9a35b (GPL-3.0-or-later). A CBV's read bound is part of its identity in Native.
    src_mask: u64,
    /// The root constants: parameter and word count ([`NONE`]: none yet), one block per stage.
    blocks: [(u32, u32); 2],
    system: bool,
    values: [u64; 64],
    src_stamp: [u64; 64],
    src_entry: [u32; 64],
    src_end: [u32; 64],
    src_shift: [u8; 64],
    words: [[u32; 64]; 2],
    /// The VA of the matching immutable upload, for stages that spill their words to a CBV.
    uploaded: [u64; 2],
    bound_clean: Option<BoundClean>,
}

impl Default for Set {
    fn default() -> Self {
        Set {
            bound_clean: None, signature: 0, system: false, bound_mask: 0, values: [u64::MAX; 64], cbv_mask: 0,
            src_mask: 0, src_stamp: [0; 64], src_entry: [0; 64], src_end: [0; 64], src_shift: [0; 64],
            blocks: [(NONE, 0); 2], words: [[0; 64]; 2], uploaded: [0; 2],
        }
    }
}

impl Set {
    /// Another root signature is set: nothing of its arguments is.
    fn anew(&mut self, signature: usize) {
        self.bound_clean = None;
        (self.signature, self.system, self.blocks) = (signature, false, [(NONE, 0); 2]);
        // Invalidate all addresses without touching eight cache lines on every signature change.
        self.bound_mask = 0;
        self.cbv_mask = 0;
        self.src_mask = 0;
    }

    #[inline]
    fn set<'a>(&mut self, list: impl FnOnce() -> Commands<'a>, n: usize, param: u32, kind: Kind, value: u64, static_cbv: bool) {
        if !self.changed(param, value) {
            return;
        }
        let Some(list) = list() else {
            // changed() recorded the value, but no command bound it.
            self.bound_mask &= !(1 << param);
            return;
        };
        if static_cbv && matches!(kind, Kind::Constants) {
            self.cbv_mask |= 1 << param;
        }
        let handle = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: value };
        // SAFETY: a parameter of the root signature in place, of this kind (the plan is made with it), and a value for it.
        unsafe {
            match (n, kind) {
                (0, Kind::Constants) => state_call!(list, SetGraphicsRootConstantBufferView(param, value)),
                (0, Kind::Shader) => state_call!(list, SetGraphicsRootShaderResourceView(param, value)),
                (0, Kind::Unordered) => state_call!(list, SetGraphicsRootUnorderedAccessView(param, value)),
                (0, Kind::Views) => state_call!(list, SetGraphicsRootDescriptorTable(param, handle)),
                (_, Kind::Constants) => state_call!(list, SetComputeRootConstantBufferView(param, value)),
                (_, Kind::Shader) => state_call!(list, SetComputeRootShaderResourceView(param, value)),
                (_, Kind::Unordered) => state_call!(list, SetComputeRootUnorderedAccessView(param, value)),
                (_, Kind::Views) => state_call!(list, SetComputeRootDescriptorTable(param, handle)),
            }
        }
    }

    /// End each static interval and force even a cache hit at the same VA to bind again.
    fn release_cbvs(&mut self, list: &ID3D12GraphicsCommandList7, n: usize, nothing: u64) {
        let mut mask = std::mem::take(&mut self.cbv_mask);
        self.bound_clean = None;
        self.bound_mask &= !mask;
        self.src_mask &= !mask;
        while mask != 0 {
            let param = mask.trailing_zeros();
            mask &= mask - 1;
            // SAFETY: only CBV parameters of the current signature are marked. The
            // aligned zero buffer stays live and unchanged throughout execution.
            unsafe {
                if n == 0 {
                    state_call!(list, SetGraphicsRootConstantBufferView(param, nothing));
                } else {
                    state_call!(list, SetComputeRootConstantBufferView(param, nothing));
                }
            }
            self.values[param as usize] = u64::MAX;
        }
    }

    #[inline]
    fn changed(&mut self, param: u32, value: u64) -> bool {
        // Even an equal GPU address can have a different source, shift or padding requirement.
        let bit = 1 << param;
        self.src_mask &= !bit;
        if self.bound_mask & bit != 0 && self.values[param as usize] == value {
            return false;
        }
        self.bound_mask |= bit;
        self.values[param as usize] = value;
        true
    }

    #[inline]
    fn source(&self, param: u32, stamp: u64, entry: u32, end: u32) -> Option<u8> {
        let p = param as usize;
        if stamp != 0 && self.src_mask & (1 << p) != 0 && self.src_stamp[p] == stamp && self.src_entry[p] == entry && self.src_end[p] == end {
            Some(self.src_shift[p])
        } else {
            None
        }
    }

    #[inline]
    fn remember(&mut self, param: u32, stamp: u64, entry: u32, end: u32, shift: u8) {
        if stamp != 0 {
            let p = param as usize;
            self.src_mask |= 1 << p;
            self.src_stamp[p] = stamp;
            self.src_entry[p] = entry;
            self.src_end[p] = end;
            self.src_shift[p] = shift;
        }
    }

    /// Remember these words. A matching block can reuse its root constants or upload.
    #[inline]
    fn block(&mut self, param: u32, words: &[u32]) -> Option<(usize, bool)> {
        let n = self.blocks.iter().position(|b| b.0 == param).or_else(|| self.blocks.iter().position(|b| b.0 == NONE))?;
        let kept = &mut self.words[n][..words.len()];
        if self.blocks[n] == (param, words.len() as u32) && *kept == *words {
            return Some((n, true));
        }
        self.blocks[n] = (param, words.len() as u32);
        kept.copy_from_slice(words);
        self.uploaded[n] = 0;
        Some((n, false))
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Constants,
    Shader,
    Unordered,
    Views,
}

/// The fixed state the list has.
#[derive(Default, PartialEq, Clone, Copy)]
struct Fixed {
    viewport: Option<[u32; 6]>,
    scissor: Option<[i32; 4]>,
    pass_scissor: Option<[i32; 4]>,
    blend: Option<[u32; 4]>,
    stencil: Option<u32>,
    bounds: Option<[u32; 2]>,
    topology: Option<i32>,
    index: Option<(u64, u32, bool)>,
}

/// The first cache line holds the context, current list and pipeline keys and
/// the options checked on both draw and dispatch. See the module.
#[repr(C, align(64))]
pub(crate) struct Recorder {
    r: Arc<Renderer>,
    ctx: usize,
    /// The engine's block of the context's queue.
    block: usize,
    /// The engine's list that has ours run.
    token: usize,
    state: usize,
    transfers: u64,
    /// The last pipeline wanted in this list.
    wanted: usize,
    compute_queue: bool,
    static_cbv: bool,
    dedup: bool,
    opt2: bool,
    record_opt: bool,
    recorder_opt: bool,
    v2: bool,
    active: Option<Pipe>,
    open: Option<Open>,
    /// Our list's number and the calls written down of it ([`listing`]).
    number: u64,
    calls: u32,
    inbox: Arc<Inbox>,
    barrier_storage: Vec<Said>,
    /// Something was recorded that is worth running.
    worked: bool,
    /// The shading rate our open list has.
    shading_rate: u8,
    pub(crate) tracker: Tracker,
    tally: Tally,
    /// Graphics, compute.
    sets: [Set; 2],
    tables: [[Table; 4]; 2],
    /// First persistent record while setting a draw's arguments, after the engine's callbacks.
    views_base: Option<u64>,
    word_scratch: Vec<u32>,
    /// Scratch for patchable overlap copies. Empty on ordinary lists.
    word_copies: Vec<(u32, u32)>,
    run_copies: Vec<(u32, overlap::Instead)>,
    /// What the dispatch being recorded is shown in the place of a texture of the engine's.
    seen: Option<raw_seen::Instead>,
    stamps: u64,
    /// What a table names is asked of memory ahead ([`super::gbuffer_fast`]).
    gbuffer_fast: bool,
    fixed: Fixed,
    vertices: [D3D12_VERTEX_BUFFER_VIEW; 16],
    vertex_count: usize,
    /// The depth bias of the next draw, where its pipeline leaves that to the list, and what the list was told.
    bias: Option<list_bias::Bias>,
    told: list_bias::Told,
    targets: Targets,
    /// The targets bound in the list are the context's (views and depth's sampled byte).
    targets_of: Option<([usize; 9], u32)>,
    bound: Vec<Bound>,
    /// The engine's pipeline record of the last draw, and the program of the API object in use.
    object: usize,
    program: Option<(usize, Arc<Program>)>,
    recent: super::programs::Recent,
    /// An already checked state for arguments().
    checked: Option<(usize, usize)>,
    /// Runs of views put together in this list, with their raw views' shifts: by run and the tables' stamps.
    runs: Map<RunKey, (u32, u32)>,
    /// The runs of views copied in a frame, by the slots they were copied from: most draws with other tables show the same ones.
    copies: Map<Vec<u32>, u32>,
    spare_keys: Vec<Vec<u32>>,
    short_copies: Map<[u32; INLINE_RUN], u32>,
    /// How often textures went from under the views so far ([`Views::let_go_of`]): copies from before that may show one.
    went: u64,
    /// The frame in which the piece and the block of the ring were taken.
    frame: u64,
    /// Constants copied for this list, by the title's address and size: their places in the tables' buffer.
    beside: Map<(u64, u32), (u64, u64)>,
    /// Copies with noughts behind them ([`Self::longer`]): of what, and how long they are.
    longer: Map<(u64, u32, u32), u64>,
    /// Queries that have begun in this list.
    asking: Vec<Asking>,
    /// Our piece of the tables' buffer and our block of the ring, and what is used of them.
    piece: (u64, u64),
    // A CPU snapshot and the immutable address for this frame. Changes get a new upload.
    hdr_upload: Option<([u32; 36], u64)>,
    ring: DrawViews,
    /// The first group of the part of a dispatch that is recorded now ([`super::parts`]).
    first_group: u32,
    /// The list that left textures where they were for the next one ([`Open::leads`]).
    led: u64,
    /// The first word of the engine's constants for the dispatch that is recorded now, where it is told something there.
    first_word: Option<u32>,
    /// What the lamps' shadows are told for it.
    lamps: lamp_history::Dispatch,
    /// How the chains of shadows go ([`raw_shadows`]).
    shadows: raw_shadows::Chains,
    vipt: paths::Segment,
    /// What builds of structures work in.
    bench: Option<structures::Bench>,
    batch: structures::Batch,
    spare: structures::Spare,
    /// Builds that wait for the end of the open list, to run beside those that follow it ([`Recorder::build_apart`]).
    apart: Vec<Vec<structures::Build>>,
    /// The copies programs read in place of textures, and which state of them this is ([`overlap::known_since`]).
    known: (u64, Arc<overlap::Known>),
    /// `Order::Note` writes deferred while our D3D12 list stays open (`LARP_PC_NO_NOTE_SPLIT`),
    /// drained strictly after `Order::Run(L)` inside `close()`.
    pending_notes: Vec<(u64, u32)>,
    /// `+0x50403a0` rotated the engine list token while our D3D12 list stayed open
    /// (`LARP_PC_NO_MARKER_SPLIT`). Refreshed at the top of both `begin()` and `close()`.
    split_pending: bool,
}

/// Reads a `T` of the context.
macro_rules! ctx {
    ($s:expr, $at:expr) => {
        peek($s.ctx + $at)
    };
    ($s:expr, $at:expr, $t:ty) => {
        peek::<$t>($s.ctx + $at)
    };
}

impl BoundClean {
    #[inline]
    fn matches(&self, ctx: usize, tables: &[Table; 4], transfers: u64, plan: &Plan, roots: &Roots, quad: u32) -> bool {
        if self.plan != std::ptr::from_ref(plan) as usize || self.quad != quad || self.transfers != transfers || &self.roots != roots {
            return false;
        }
        let (ready, constants, ..) = Pipe::Graphics.values();
        for (i, &(layout, _)) in roots.tables.iter().enumerate() {
            if layout != 0 {
                let t = &tables[i];
                if t.dirty || t.stamp != self.stamps[i] || peek::<u64>(ctx + ready + 8 * i) != 0 {
                    return false;
                }
            }
        }
        self.constants[..self.len].iter().all(|&(dword, value)| peek::<u32>(ctx + constants + 4 * dword as usize) == value)
    }

    fn capture(r: &Recorder, plan: &Plan, roots: Roots, quad: u32) -> Option<Self> {
        let mut clean = Self {
            plan: std::ptr::from_ref(plan) as usize, roots, quad, transfers: r.tracker.transfers, ..Self::default()
        };
        for (i, &(layout, _)) in roots.tables.iter().enumerate() {
            if layout != 0 {
                let t = &r.tables[0][i];
                if t.dirty || t.ready != 0 || t.run != NONE || t.stamp == 0 {
                    return None;
                }
                clean.stamps[i] = t.stamp;
            }
        }
        let reusable = |slot, param, entry, end| {
            roots.table_at(slot).is_some_and(|i| r.sets[0].source(param, clean.stamps[i], entry, end).is_some())
        };
        for stage in &plan.stages {
            // Root addresses account for memory/shadows, AS locations can move,
            // and descriptor runs must still bring pending views to the heap.
            if !stage.structures.is_empty() || !stage.root_srvs.is_empty() || !stage.root_uavs.is_empty() || !stage.root_cbvs.is_empty()
                || !stage.srvs.is_empty() || !stage.uavs.is_empty() || stage.samplers.iter().any(|s| s.slot != 0xff)
                || stage.raw_srvs.iter().any(|v| !reusable(v.slot, v.param, v.entry, 0))
                || stage.cbvs.iter().any(|v| !reusable(v.slot, v.param, v.entry, v.end))
            {
                return None;
            }
            if let Some(w) = &stage.words {
                for &(_, source) in &w.from {
                    match source {
                        Source::Constant { dword, .. } => {
                            let at = Pipe::Graphics.values().1 + 4 * dword as usize;
                            *clean.constants.get_mut(clean.len)? = (dword, ctx!(r, at));
                            clean.len += 1;
                        }
                        Source::Table { slot, .. } if roots.table_at(slot).is_some() => {}
                        Source::Zero | Source::QuadMask | Source::RawShifts => {}
                        _ => return None,
                    }
                }
            }
        }
        Some(clean)
    }
}

/// See [`ctx`].
#[inline(always)]
fn peek<T: Copy>(place: usize) -> T {
    // SAFETY: a place in the context, whose thread we are on (every caller's promise).
    unsafe { get(place) }
}

#[path = "../journal/taps/recorder.rs"]
pub(crate) mod tap;

#[path = "transfer.rs"]
mod transfer;
use transfer::{Asking, Queries, Uploads};
#[path = "structures.rs"]
mod structures;
pub(super) use structures::ScratchSweep;
#[path = "estimate.rs"]
pub(crate) mod estimate;
use estimate::{Estimate, Role};
#[path = "vipt/record.rs"]
mod paths;
#[path = "prove.rs"]
mod proof;

/// Startup passes the very pack used by the pipeline workers here, even when proofs are off. Hand the
/// result to the renderer constructed next on this thread. A renderer without a pack check never trims.
pub(crate) mod prove {
    use super::super::{desc::Stage, dlss_inputs, pack::Pack, theirs};
    pub(super) use super::proof::{Call, on};
    #[cfg(test)]
    pub(super) use super::proof::{asked_for, turns_anew, waits};
    use super::{GI_RESOLVE, proof, shipped_resolve};

    thread_local! {
        static TRIM: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    pub(crate) fn asked(pack: &Pack) -> Vec<(u64, u8)> {
        TRIM.set(dlss_inputs::says("LARP_PC_GI_34FB_TRIM")
            && !theirs::wanted(GI_RESOLVE)
            && (std::env::var_os("LARP_PC_RENDER_SWAP").is_none() || super::super::screen::on("LARP_PC_TRIM_34FB_ALLOW_SWAP"))
            && pack.find(GI_RESOLVE, Stage::Compute).is_some_and(|p| {
                shipped_resolve(&p.code) && p.bindings.cbvs.iter().any(|v| (v.register, v.slot, v.entry) == (128, 1, 28))
            }));
        proof::asked(pack)
    }

    pub(super) fn take_trim_34fb() -> bool {
        TRIM.take()
    }
}
#[path = "keep_draws.rs"]
mod keep_draws;
#[path = "lamp_history.rs"]
pub(super) mod lamp_history;

impl Recorder {
    /// `compute_queue`: the context records for a compute queue.
    pub(crate) fn new(r: Arc<Renderer>, ctx: usize, compute_queue: bool, inbox: Arc<Inbox>) -> Result<Recorder, String> {
        Ok(Recorder {
            targets: Targets::new(&r.device)?,
            r,
            ctx,
            block: ctx + if compute_queue { engine::COMPUTE_BLOCK } else { engine::GRAPHICS_BLOCK },
            compute_queue,
            shading_rate: 0,
            static_cbv: super::rootsig::static_cbv(),
            dedup: super::dlss_inputs::says("LARP_PC_RECORDER_STATE_DEDUP"),
            opt2: opt2(),
            record_opt: super::dlss_inputs::says("LARP_PC_RECORD_OPT"),
            recorder_opt: super::dlss_inputs::says("LARP_PC_RECORDER_OPT"),
            v2: super::dlss_inputs::says("LARP_PC_RECORDER_V2"),
            open: None,
            token: 0,
            number: 0,
            calls: 0,
            inbox,
            barrier_storage: Vec::new(),
            worked: false,
            tracker: Tracker::recording(compute_queue),
            tally: Tally::default(),
            sets: Default::default(),
            tables: Default::default(),
            views_base: None,
            word_scratch: Vec::new(),
            word_copies: Vec::new(),
            run_copies: Vec::new(),
            seen: None,
            stamps: 0,
            gbuffer_fast: super::gbuffer_fast::on(),
            fixed: Fixed::default(),
            transfers: 0,
            vertices: Default::default(),
            vertex_count: 0,
            active: None,
            state: 0,
            bias: None,
            told: Default::default(),
            targets_of: None,
            bound: Vec::new(),
            object: 0,
            program: None,
            recent: Default::default(),
            wanted: 0,
            checked: None,
            runs: Map::default(),
            copies: Map::default(),
            spare_keys: Vec::new(),
            short_copies: Map::default(),
            went: 0,
            frame: 0,
            beside: Map::default(),
            longer: Map::default(),
            asking: Vec::new(),
            piece: (0, PIECE),
            hdr_upload: None,
            ring: DrawViews::new(),
            first_group: 0,
            led: 0,
            first_word: None,
            lamps: Default::default(),
            shadows: Default::default(),
            vipt: paths::Segment::default(),
            bench: None,
            batch: Default::default(),
            spare: Default::default(),
            apart: Vec::new(),
            known: Default::default(),
            pending_notes: Vec::new(),
            split_pending: false,
        })
    }

    pub(crate) fn renderer(&self) -> Arc<Renderer> {
        self.r.clone()
    }

    /// The same for the time of a call, without another count of it: all threads that record would change that count, in one line of the
    /// processor's cache, dozens of times a draw.
    #[inline(always)]
    pub(super) fn shared<'a>(&self) -> &'a Renderer {
        // SAFETY: `self.r` is there until the recorder is gone and never becomes another; nobody keeps this longer than the call it is asked in.
        unsafe { &*Arc::as_ptr(&self.r) }
    }

    /// The work recorded from here on is of this kind ([`clock`], [`crash`]).
    #[inline]
    pub(super) fn mark(&mut self, kind: u64, name: impl Fn() -> String) {
        // (Programs and what lies in a list by itself say more of themselves.)
        if kind < NOTHING && kind != clock::ASIDE
            && let Some(open) = &self.open
        {
            trail::kind(open, kind);
        }
        self.crumb(&name);
        if let Some(clock) = clock::running()
            && let Some(open) = &mut self.open
        {
            clock.mark(open, kind, name);
        }
    }

    /// Says of what comes next what it is, for when the card stops at it ([`crash`]).
    #[inline]
    pub(super) fn crumb(&mut self, name: impl Fn() -> String) {
        if crash::on()
            && let Some(open) = &mut self.open
        {
            crash::mark(open, name());
        }
    }

    /// Gives in what was counted here.
    pub(super) fn tell(&mut self) {
        self.ring.report(&self.r.views);
        let c = std::mem::take(&mut self.tracker.counts);
        self.tally.barriers += c.emitted;
        self.tally.changes += c.textures;
        self.tally.entered += c.entered;
        self.tally.handed += c.handed;
        self.r.counts.take(&mut self.tally);
    }

    fn put<T>(&self, at: usize, value: T) {
        // SAFETY: a place in the context, whose thread we are on (every caller's promise).
        unsafe { ((self.ctx + at) as *mut T).write(value) }
    }

    /// Where the arguments of an indirect draw or dispatch lie: `offset` bytes into a buffer of the engine's.
    ///
    /// # Safety
    /// `buffer` is a buffer object of the engine's, alive for the call.
    pub(crate) unsafe fn arguments_in(&self, buffer: usize, offset: u32) -> u64 {
        // SAFETY: the caller's.
        unsafe { (self.r.engine.address_of)(buffer) + transfer::within(buffer) + u64::from(offset) }
    }

    /// The list, as long as one is open.
    fn list(&self) -> Option<ID3D12GraphicsCommandList7> {
        commands(&self.open, None).cloned()
    }

    /// Refreshes `self.token` from `[self.block + block::LIST]` after a skipped `+0x50403a0` pass-marker
    /// split. Invoked at the top of both `begin()` and `close()` so job-tail splits with zero
    /// subsequent draws still attach `Order::Run(L)` and `pending_notes` to the fresh engine list token.
    #[inline]
    unsafe fn refresh_split_token(&mut self) {
        if self.split_pending {
            self.split_pending = false;
            // SAFETY: this thread owns the context and its engine command-list block.
            let cur = unsafe { get::<usize>(self.block + block::LIST) };
            if cur != 0 {
                self.token = cur;
            }
        }
    }

    /// Whether an open graphics list can safely remain open across a `+0x50403a0` pass-marker split.
    /// Rejects compute queues, listing mode, pending async BLAS builds, and overlap copy-only lists.
    pub(crate) fn can_skip_marker_split(&mut self) -> bool {
        if self.compute_queue || listing::on() || !self.apart.is_empty() || self.open.is_none() {
            return false;
        }
        if overlap::live() && self.is_all(false) {
            return false;
        }
        // SAFETY: this thread owns the context and its engine command-list block.
        unsafe {
            self.refresh_split_token();
            get::<usize>(self.block + block::LIST) == self.token
        }
    }

    /// Records that `+0x50403a0` closed the previous engine token and allocated a fresh one while our D3D12 list
    /// remained open.
    pub(crate) fn note_engine_split(&mut self) {
        self.split_pending = true;
    }

    /// Buffers an `Order::Note` while our D3D12 list stays open on `token`, or forwards it directly
    /// to `List::at(token)` when no matching list is open.
    pub(crate) fn writes_note(&mut self, token: usize, address: u64, value: u32) {
        // SAFETY: this thread owns the context and its engine command-list block.
        unsafe { self.refresh_split_token() };
        if self.open.is_some() && token == self.token {
            // drain_pending_notes emits these strictly after Run(L). They cannot
            // overwrite indirect counts between two dispatches inside L.
            self.pending_notes.push((address, value));
        } else {
            self.vipt.cleared = None;
            // SAFETY: same live engine token as above.
            if let Some(list) = unsafe { super::objects::List::at(token) } {
                list.put(super::submit::Order::Note { address, value });
            }
        }
    }

    /// Emits deferred `Order::Note`s onto `self.token` strictly after `Order::Run(L)`.
    fn drain_pending_notes(&mut self) {
        if self.pending_notes.is_empty() {
            return;
        }
        // SAFETY: `self.token` is the engine list token owned by this recorder.
        let list = unsafe { super::objects::List::at(self.token) };
        for (address, value) in self.pending_notes.drain(..) {
            if let Some(list) = list {
                list.put(super::submit::Order::Note { address, value });
            }
        }
    }

    /// Opens a list of ours: the next thing the engine's list has its queue do ([`super::submit::Order`]). `false`: there is none to be had.
    ///
    /// # Safety
    /// This and every other `unsafe` function here: the recorder's context is one of the engine's, and this is the thread that records
    /// into it.
    #[inline]
    pub(crate) unsafe fn begin(&mut self) -> bool {
        // SAFETY: this thread owns the context and its list token.
        unsafe { self.refresh_split_token() };
        if self.open.is_some() && unsafe { get::<usize>(self.block + block::LIST) } == self.token {
            return true;
        }
        // SAFETY: the caller's.
        unsafe { self.open_list() }
    }

    #[cold]
    unsafe fn open_list(&mut self) -> bool {
        super::busy::here(super::busy::Role::Records);
        let r = self.shared();
        let list = self.block + block::LIST;
        let take = if self.compute_queue { r.engine.take_async } else { r.engine.take };
        // SAFETY: the caller's; the engine's own functions for a block of a context of its.
        unsafe {
            if self.open.is_some() {
                // (The engine closed its list without telling us: a way out we do not know.)
                r.why("a list of the engine's went before ours was ended");
                self.end();
            }
            if get::<usize>(list) == 0 {
                take(self.block);
            }
            self.token = get::<usize>(list);
            self.split_pending = false;
        }
        if self.token == 0 {
            r.why("no list of the engine's to run ours in front of");
            return false;
        }
        match r.lists.open(self.compute_queue) {
            Ok(mut open) => {
                open.behind = if self.tracker.carried() { self.led } else { 0 };
                self.number = listing::number();
                open.name = self.number;
                if overlap::watches() {
                    open.touch = Some(Box::default());
                    overlap::settle(&r.device, &r.textures);
                    if let Some(known) = overlap::known_since(&mut self.known.0) {
                        self.known.1 = known;
                    }
                }
                // SAFETY: a fresh list of ours; heaps that live as long as we do.
                unsafe { open.list.SetDescriptorHeaps(&r.views.heaps()) };
                work::begins(&open);
                self.open = Some(open);
                // (A new list shades 1x1. Not in `reset_list_state`: that also runs within a list, which keeps its rate.)
                self.shading_rate = 0;
            }
            Err(why) => {
                r.why(&why);
                return false;
            }
        }
        self.worked = false;
        self.calls = 0;
        self.wanted = 0;
        self.checked = None;
        self.reset_list_state();
        self.runs.clear();
        self.beside.clear();
        self.longer.clear();
        // What is left of a piece or a block goes with its frame: some frames on it is another recorder's. (Each of the engine's: a copy shows what a
        // view was then.)
        let frame = r.ends.all();
        let new_frame = self.frame != frame;
        self.ring.begin(new_frame);
        if new_frame {
            (self.frame, self.piece.1) = (frame, PIECE);
            self.hdr_upload = None;
        }
        if std::mem::replace(&mut self.went, r.views.went()) != self.went || new_frame {
            self.forget_copies();
        }
        self.tables.iter_mut().flatten().for_each(|t| t.dirty = true);
        self.tracker.open_list(!self.compute_queue && lean());
        true
    }

    fn forget_copies(&mut self) {
        // Retain storage for long descriptor keys, never their frame-local slots.
        self.spare_keys.extend(self.copies.drain().map(|(key, _)| key));
        self.short_copies.clear();
    }

    /// Something went from under the views, or came, in the middle of the list ([`Views::twins_turned`]): what was copied of them for it, and what the
    /// list has set by them, is made anew for what comes.
    #[cold]
    fn views_turned(&mut self) {
        self.went = self.r.views.went();
        self.forget_copies();
        self.runs.clear();
        self.checked = None;
        self.tables.iter_mut().flatten().for_each(|t| t.dirty = true);
        // Forgetting an address does not end a static CBV's execution interval.
        self.release_for_write(None);
        // (Whoever is recording has said which pipe it is by now: that stays.)
        let active = self.active;
        self.reset_list_state();
        self.active = active;
    }

    /// Our list ends here, if one is open: it runs in front of the engine's list it was begun for. Every texture is at home behind it.
    pub(crate) fn end(&mut self) {
        // (What a split left away from home goes there before anybody else comes.)
        // SAFETY: our context, on its thread, as for every end.
        if self.open.is_none() && self.tracker.carried() && !unsafe { self.begin() } {
            self.r.why("no list to take textures home in");
            self.tracker.leave();
            self.tracker.forget();
        }
        self.close(false);
    }

    /// The same where the engine only goes on with another list of the same segment: that one runs right behind this one.
    pub(crate) fn split(&mut self) {
        // (Lists that are written down are whole by themselves; so are those that may go in front of others.)
        let alone = overlap::live() && self.is_all(false);
        self.close(!alone && lean() && !self.compute_queue && !listing::on() && (self.worked || self.tracker.carried()));
    }

    pub(super) fn before_wait(&mut self) {
        if !self.compute_queue && self.apart.is_empty() && self.tracker.can_wait() {
            self.split();
        } else {
            self.end();
        }
    }

    fn close(&mut self, split: bool) {
        self.vipt.cleared = None;
        // Refresh a skipped `+0x50403a0` engine token before emitting `Order::Run(L)` or draining notes
        // so job-tail splits with zero following draws never push onto the closed predecessor token.
        // SAFETY: this thread owns the context and its engine command-list block.
        unsafe { self.refresh_split_token() };
        let r = self.shared();
        // (The list is asked for before this one is over: without one the builds go into this one.)
        let mut apart = None;
        if self.open.is_some() && !self.apart.is_empty() {
            apart = r.lists.open(true).inspect_err(|why| r.why(why)).ok();
            if apart.is_none() {
                // SAFETY: our context, on its thread, as for every end.
                unsafe { self.traces() };
            }
        }
        let Some(mut open) = self.open.take() else {
            self.drain_pending_notes();
            return;
        };
        self.end_queries(&open.list);
        // (One that goes on from another has at least to take its textures home, or to do what it did for the next.)
        let worked = self.worked || self.tracker.carried() && (!split || self.tracker.emitted());
        if let Some(touch) = &mut open.touch {
            self.tracker.touched(|texture, written| if written { touch.writes.push(texture) } else { touch.reads(texture, By::Test) });
        }
        let read = if split {
            self.tracker.carry();
            // Readbacks that share an address go in list order, even when the layouts stay.
            self.tracker.written()
        } else {
            self.tracker.leave()
        };
        r.views.settle();
        if worked {
            super::lives::closes(open.name);
            open.leads = split.then(|| self.tracker.split());
            self.led = if split { open.name } else { 0 };
            if !split {
                if let Some(clock) = clock::running() {
                    clock.mark(&mut open, clock::HOME, || "back to the layouts between lists".into());
                }
                trail::kind(&open, clock::HOME);
                // leave() already resolved the scope. emit() widens command-local waits.
                self.tracker.emit_said(&open.list);
            }
            let mut late = None;
            if self.compute_queue {
                late = self.bring_rows(&mut open, &read);
            } else {
                r.textures.wrote(read);
            }
            if listing::on() {
                // SAFETY: the list's end; everything went home.
                unsafe { listing::left(self.number, &open.list, &r.device, self.tracker.seen()) };
            }
            if let Some(clock) = clock::running() {
                clock.close(&mut open);
            }
            work::ends(&open);
            trail::ends(&open);
            // SAFETY: a list of ours, recorded on this thread.
            if let Err(e) = unsafe { open.list.Close() } {
                r.why(&format!("a list that does not close: {e}"));
                r.lists.waste(open);
                self.apart.clear();
                apart.into_iter().chain(late).for_each(|open| r.lists.waste(open));
                self.drain_pending_notes();
                return;
            }
            self.tally.lists += 1;
            crash::sent(&mut open);
            let name = open.name;
            r.lists.send(open, self.token);
            if let Some(mut open) = late {
                open.behind = name;
                crash::sent(&mut open);
                r.lists.send_late(open, self.token);
            }
            if let Some(mut open) = apart {
                open.behind = name;
                // SAFETY: our context, on its thread; what the builds read was put into the list that was just sent.
                unsafe { self.build_apart(open) };
            }
        } else {
            // (Builds that wait are work: there are none here.)
            self.apart.clear();
            apart.into_iter().for_each(|open| r.lists.waste(open));
            if !split {
                self.tracker.forget();
            }
            self.tally.wasted += 1;
            // SAFETY: as above.
            let _ = unsafe { open.list.Close() };
            r.lists.waste(open);
        }
        self.drain_pending_notes();
        self.tell();
    }

    /// Records something of our own in a list by itself, with textures of ours at home for it. `false`: there is no list to be had.
    ///
    /// # Safety
    /// See [`Self::begin`].
    #[track_caller]
    pub(crate) unsafe fn aside(&mut self, textures: &[Arc<Tex>], f: impl FnOnce(&ID3D12GraphicsCommandList7)) -> bool {
        // (Which of them it writes nobody says.)
        // SAFETY: the caller's.
        unsafe { self.aside_with(textures, None, &[], false, f) }
    }

    /// The same for work that reads some and writes others, and nothing else that anybody but the recording of a frame's own lists is at: the end of the
    /// last frame need not be over for it ([`overlap`]).
    ///
    /// # Safety
    /// See [`Self::begin`].
    #[track_caller]
    pub(super) unsafe fn aside_at(&mut self, reads: &[Arc<Tex>], writes: &[Arc<Tex>], f: impl FnOnce(&ID3D12GraphicsCommandList7)) -> bool {
        // SAFETY: the caller's.
        unsafe { self.aside_reading(reads, writes, &[], f) }
    }

    /// As `aside_at`, with (GPU address, length) pairs for root SRVs read by this list.
    #[track_caller]
    pub(super) unsafe fn aside_reading(&mut self, reads: &[Arc<Tex>], writes: &[Arc<Tex>], buffers: &[(u64, u64)], f: impl FnOnce(&ID3D12GraphicsCommandList7)) -> bool {
        // SAFETY: the caller's.
        unsafe { self.aside_with(&[reads, writes].concat(), Some((reads, writes)), buffers, false, f) }
    }

    /// As aside, with an explicit dependency for DLSS guide generation.
    #[track_caller]
    pub(super) unsafe fn aside_guides(&mut self, textures: &[Arc<Tex>], paths: bool, f: impl FnOnce(&ID3D12GraphicsCommandList7)) -> bool {
        // SAFETY: the caller's, as for aside.
        unsafe { self.aside_with(textures, None, &[], paths, f) }
    }

    #[track_caller]
    unsafe fn aside_with(&mut self, textures: &[Arc<Tex>], says: Option<(&[Arc<Tex>], &[Arc<Tex>])>, buffers: &[(u64, u64)], reads_vipt_paths: bool, f: impl FnOnce(&ID3D12GraphicsCommandList7)) -> bool {
        self.end();
        // SAFETY: the caller's.
        if !unsafe { self.begin() } {
            return false;
        }
        if let Some(open) = &mut self.open {
            open.reads_vipt_paths = reads_vipt_paths;
        }
        if super::pt::owns_indirect() {
            // The isolated lighting and DLSS lists can read the TLAS. Join queued builds
            // in Native's normal submission order before using the structures.
            unsafe { self.traces() };
        }
        textures.iter().for_each(|t| self.tracker.open(t));
        tap::aside(textures, says);
        let at = Location::caller();
        // (Without the clock the kind stays the one it always was: nothing is worked out for it.)
        let kind = if clock::running().is_some() { clock::ours_kind(at) } else { clock::ASIDE };
        self.mark(kind, || clock::ours_name(at));
        if let Some(open) = &self.open {
            trail::aside(open, Location::caller());
        }
        if let Some(touch) = self.touch() {
            touch.ours = says.is_none();
            let (reads, writes) = says.unwrap_or((textures, textures));
            reads.iter().for_each(|t| touch.reads(t.id, By::Ours));
            touch.writes.extend(writes.iter().map(|t| t.id));
            if !buffers.is_empty() && track_helper_reads() {
                for &(va, len) in buffers {
                    touch.bytes(va, len, false);
                }
            }
        }
        self.release_for_write(None);
        let Some(list) = commands(&self.open, None) else { return false };
        self.tracker.emit(list);
        f(list);
        textures.iter().for_each(|t| self.tracker.after_visit(t, Range::whole(t)));
        self.tracker.memory();
        self.worked = true;
        self.end();
        true
    }

    /// Whether the end of the frame may run beside the next one from here on ([`overlap`]).
    pub(super) fn may_end_beside(&self) -> bool {
        !self.compute_queue && overlap::ready() && overlap::watches()
    }

    /// Records something of our own that only computes, in a list by itself: [`Lists::send_alone`]. It reads the textures with these numbers and writes
    /// those, all of them at home before and after; `copied` was copied just before, for the end of the frame. `false`: there is no list to be had, and nothing was recorded.
    ///
    /// # Safety
    /// See [`Self::begin`].
    #[track_caller]
    pub(super) unsafe fn alone(&mut self, reads: &[u32], writes: &[u32], copied: Vec<Arc<overlap::Twin>>, f: impl FnOnce(&ID3D12GraphicsCommandList7)) -> bool {
        self.end();
        let r = self.shared();
        let mut open = match r.lists.open(true) {
            Ok(open) => open,
            Err(why) => {
                r.why(&why);
                return false;
            }
        };
        open.name = listing::number();
        tap::alone(reads, writes, open.name);
        let mut touch = Box::<Touch>::default();
        reads.iter().for_each(|&t| touch.reads(t, By::View(overlap::RAYS)));
        touch.writes.extend(writes);
        touch.copied = copied;
        open.touch = Some(touch);
        work::begins(&open);
        if let Some(clock) = clock::running() {
            let at = Location::caller();
            clock.mark(&mut open, clock::ours_kind(at), || clock::ours_name(at));
        }
        trail::aside(&open, Location::caller());
        f(&open.list);
        if let Some(clock) = clock::running() {
            clock.close(&mut open);
        }
        work::ends(&open);
        trail::ends(&open);
        // SAFETY: a list of ours, recorded on this thread.
        if let Err(e) = unsafe { open.list.Close() } {
            r.why(&format!("a list that does not close: {e}"));
            r.lists.waste(open);
            return true;
        }
        crash::sent(&mut open);
        r.lists.send_alone(open, self.token);
        true
    }

    /// What the open list is said to touch, if anybody asks.
    #[inline]
    pub(super) fn touch(&mut self) -> Option<&mut Touch> {
        if self.r.fast_lookup && !self.has_touch() {
            return None;
        }
        let [compute, vertex, pixel] = self.hashes();
        let touch = self.open.as_mut().and_then(|o| o.touch.as_deref_mut())?;
        touch.program = compute.or(pixel).or(vertex).unwrap_or(0);
        Some(touch)
    }

    #[inline]
    fn has_touch(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.touch.is_some())
    }

    /// Only within arguments(): the list and program stay the same throughout all stages.
    #[inline]
    fn argument_touch(&mut self) -> Option<&mut Touch> {
        if self.r.fast_lookup { self.open.as_mut()?.touch.as_deref_mut() } else { self.touch() }
    }

    /// A program of the draw or dispatch being recorded sees `slot`, which shows the engine's `record`. Where it is to read a copy of a texture, the slot
    /// that shows the copy; `run_copies` has it with `place`, its place in the run.
    unsafe fn sees(&mut self, slot: u32, record: u64, unordered: bool, place: u32) -> u32 {
        let r = self.shared();
        let Some(touch) = self.argument_touch() else { return slot };
        let texture = r.views.texture_in(slot);
        if texture == 0 {
            let (va, len, _) = r.views.bytes_in(slot);
            touch.bytes(va, len, unordered);
            if unordered && touch.program == overlap::MEASURES && len == 16 && r.views.shift(slot) == 0 {
                // SAFETY: the caller's.
                return unsafe { self.measures(record, va, place) }.unwrap_or(slot);
            }
            return slot;
        }
        if unordered {
            touch.writes.push(texture);
            return slot;
        }
        let program = touch.program;
        // SAFETY: the caller's.
        if let Some((to, instead)) = unsafe { self.copy_for(program, texture, record) } {
            self.run_copies.push((place, instead));
            return to;
        }
        if let Some(touch) = self.argument_touch() {
            touch.reads(texture, By::View(program));
        }
        slot
    }

    /// The program writes the light's measure, at the engine's `record`, through a view of its own that can be turned to other memory until the list goes.
    /// `None`: that is not to be had.
    unsafe fn measures(&mut self, record: u64, va: u64, place: u32) -> Option<u32> {
        let r = self.shared();
        // SAFETY: the caller's: a record the engine wrote.
        let (address, _) = (record != 0).then(|| unsafe { r.views.bytes_shown(record) }).flatten()?;
        let (buffer, from) = r.space.place_of_any(address)?;
        let to = self.ring_slots(1);
        // SAFETY: as above.
        if !unsafe { r.views.transient(to, record) } {
            return None;
        }
        let at = r.views.place(to);
        self.argument_touch()?.later = Some(overlap::Later { buffer: buffer.clone(), from, va, place, at, address, buffers: Arc::downgrade(&r.buffers) });
        Some(to)
    }

    /// A new slot that shows the copy of a texture the program is to read, if there is one, the way the engine's `record` shows the texture.
    unsafe fn copy_for(&mut self, program: u64, texture: u32, record: u64) -> Option<(u32, overlap::Instead)> {
        if self.known.1.is_empty() || !overlap::live() || record == 0 {
            return None;
        }
        let twin = self.known.1.twin(texture, program).cloned()?;
        let tex = twin.of.upgrade()?;
        let (r, to) = (self.shared(), self.ring_slots(1));
        // SAFETY: the caller's: a record the engine wrote.
        let Some(words) = (unsafe { r.views.copy_shown(to, record, &tex, &twin.twin) }) else {
            // SAFETY: as above.
            overlap::cannot_show(texture, program, &unsafe { r.views.read(record) }.map_or_else(String::new, |says| format!("{says:?}")));
            return None;
        };
        Some((to, overlap::Instead { tex, twin, program, at: r.views.place(to), words }))
    }

    /// The number of the list begun last ([`Open::name`]).
    pub(crate) fn last(&self) -> u64 {
        self.number
    }

    /// The engine's segment ended: what it said of textures is said anew.
    pub(crate) fn segment(&mut self) {
        self.end();
        self.tracker.segment();
        // (Between two segments a recorder keeps no texture alive.)
        self.bound.clear();
        self.program = None;
        self.object = 0;
        self.shadows.anew();
        self.vipt = paths::Segment::default();
    }

    /// The bits raised for a draw or dispatch, after the passes that want to be called were; and those before that.
    ///
    /// The graphics context keeps two sets, one for its draws and one for its dispatches: what is raised counts for both, and each takes its
    /// own away. A compute queue's context has the raised bits alone.
    unsafe fn raised(&mut self, pipe: Pipe) -> (u64, u64) {
        const SETS: [(usize, u64); 2] = [(at::DRAW_BITS, engine::DRAW_MASK), (at::DISPATCH_BITS, engine::DISPATCH_MASK)];
        let pending: u64 = ctx!(self, at::PENDING);
        let own = usize::from(pipe == Pipe::Compute);
        // Only a callback can observe the intermediate masks or raise more
        // bits on this thread. It must still see exactly the engine's two sets.
        if self.v2 && pending & engine::CALL_BACK == 0 {
            if pipe == Pipe::Async {
                self.put(at::PENDING, 0u64);
                return (pending, pending);
            }
            let ((mine, mask), (others, other_mask)) = (SETS[own], SETS[1 - own]);
            let bits = ctx!(self, mine, u64) | pending & mask;
            if bits & engine::CALL_BACK == 0 {
                self.put(mine, 0u64);
                if pending != 0 {
                    self.put(at::PENDING, 0u64);
                    self.put(others, ctx!(self, others, u64) | pending & other_mask);
                }
                return (bits, bits);
            }
        }
        let before = if pipe == Pipe::Async {
            pending
        } else {
            SETS.iter().for_each(|&(place, mask)| self.put(place, ctx!(self, place, u64) | pending & mask));
            self.put(at::PENDING, 0u64);
            ctx!(self, SETS[own].0)
        };
        let callback: usize = ctx!(self, at::CALLBACK);
        if before & engine::CALL_BACK != 0 && callback != 0 {
            let status: usize = ctx!(self, at::STATUS);
            // SAFETY: the context's status word, which the engine changes with locked instructions too; its callback, as it calls it.
            unsafe {
                let status = &*(status as *const std::sync::atomic::AtomicU32);
                status.fetch_add(0x400_0000, Relaxed);
                std::mem::transmute::<usize, extern "system" fn(usize, u64, usize)>(callback)(self.ctx, before, ctx!(self, at::CALLBACK_DATA));
                status.fetch_sub(0x400_0000, Relaxed);
            }
        }
        // With what the callback raised.
        let more: u64 = ctx!(self, at::PENDING);
        self.put(at::PENDING, 0u64);
        if pipe == Pipe::Async {
            return (before | more, before);
        }
        let ((mine, _), (others, mask)) = (SETS[own], SETS[1 - own]);
        let bits = ctx!(self, mine, u64) | more;
        self.put(mine, 0u64);
        self.put(others, ctx!(self, others, u64) | more & mask);
        (bits, before)
    }

    /// Notes which tables a pipe's bits say are others now.
    fn note_tables(&mut self, pipe: usize, bits: u64) {
        const TABLES: u64 = engine::table_bits(0) | engine::table_bits(1) | engine::table_bits(2) | engine::table_bits(3);
        if self.r.fast_lookup && bits & TABLES == 0 {
            return;
        }
        for (i, t) in self.tables[pipe].iter_mut().enumerate() {
            t.dirty |= bits & engine::table_bits(i) != 0;
        }
    }

    /// The engine's barriers that wait in the context: what they say of our textures.
    ///
    /// # Safety
    /// See [`Self::begin`].
    #[inline]
    pub(crate) unsafe fn barriers(&mut self) {
        // SAFETY: this context belongs to the calling thread. As in take_into,
        // messages published after the acquire belong to the next drain.
        if self.opt2 && !self.inbox.1.load(Acquire) && unsafe { get::<u32>(self.block + block::GROUP_COUNT) } == 0 {
            return;
        }
        // SAFETY: the caller's.
        unsafe { self.drain_barriers() };
    }

    unsafe fn drain_barriers(&mut self) {
        // (What was written down came before any barrier that waits now.)
        let mut said = if self.r.fast {
            let mut said = std::mem::take(&mut self.barrier_storage);
            self.inbox.take_into(&mut said);
            // SAFETY: the caller's. Finish taking the records before processing any of them.
            unsafe { append_waiting(self.block, &mut said) };
            said
        } else {
            let mut said = self.inbox.take();
            // SAFETY: the caller's.
            said.extend(unsafe { waiting(self.block) });
            said
        };
        let log = !self.opt2 || listing::on();
        for s in said.drain(..) {
            if log {
                self.note(|| format!("SAID {s:x?}"));
            }
            match s {
                Said::First { object, range, written } => self.first_use(object, range, written),
                Said::Texture { sync, access, layouts, object, sub } => {
                    // A shader read and a copy both use Home. A copy over a read needs the engine's wait too.
                    if matches!(layouts[0], WRITTEN | 8 | 10) || layouts[1] == 8 || access[1] & D3D12_BARRIER_ACCESS_COPY_DEST.0 as u32 != 0 {
                        self.wait(Wait::of(sync, access).unwrap_or(Wait::FULL));
                    }
                    self.texture_barrier(layouts, object, sub);
                }
                Said::Memory { sync, access } => {
                    if let Some(w) = Wait::of(sync, access) {
                        self.wait(w);
                    }
                }
                Said::Everything => self.tracker.memory(),
            }
        }
        if self.r.fast {
            self.barrier_storage = said;
        }
    }

    /// What comes waits for what was before it.
    fn wait(&mut self, w: Wait) {
        // (What a compute queue knows no word for is not worth telling apart.)
        if self.compute_queue || !waits::exact() { self.tracker.memory() } else { self.tracker.wait(w) }
    }

    /// [`Renderer::texture`], for a barrier. What shaders write in place of a depth texture may be made just now, by us or by somebody else, and the
    /// list may have copies of views from before that.
    fn texture_for(&mut self, object: usize, written: bool) -> Option<Arc<Tex>> {
        let tex = self.r.texture(object, written)?;
        if written && tex.has_beside() && self.open.is_some() && self.went != self.r.views.went() {
            self.views_turned();
        }
        Some(tex)
    }

    /// One texture barrier of the engine's: its layouts before and after, the texture, the part.
    pub(crate) fn texture_barrier(&mut self, layouts: [u32; 2], object: usize, sub: [u32; 6]) {
        let after = layouts[1];
        if let Some(tex) = self.texture_for(object, after == WRITTEN) {
            tap::barrier(&tex, layouts, sub);
            // (Targets become ones when they are bound.)
            let target = matches!(after, 2 | 4);
            // Between halves of a split, enter keeps the pending changes instead of rebuilding them.
            let now = self.open.is_some() || self.tracker.carried();
            self.tracker.state(&tex, Range::of_barrier(sub, &tex), after == WRITTEN, now && !target);
        }
    }

    /// The engine wants a texture in a state for the first time in its segment (`written`: shaders write it).
    pub(crate) fn first_use(&mut self, object: usize, range: [u16; 3], written: bool) {
        if let Some(tex) = self.texture_for(object, written) {
            self.tracker.state(&tex, Range::of_engine(range, &tex), written, self.open.is_some() || self.tracker.carried());
        }
    }

    /// A new list has no inherited bindings, even when its COM address is reused.
    /// External passes (including DLSS and PT) record in isolated lists via aside/alone.
    /// Any future inline bundle or heap replacement must also invalidate these shadows.
    fn reset_list_state(&mut self) {
        self.active = None;
        self.state = 0;
        self.sets.iter_mut().for_each(|set| set.anew(0));
        self.reset_draw_state();
        self.transfers = self.tracker.transfers;
    }

    fn reset_draw_state(&mut self) {
        self.fixed = Fixed::default();
        self.vertex_count = 0;
        self.targets_of = None;
    }

    /// Check both pipes before any state setter or clean-argument shortcut. Clears
    /// and copies advance transfers. Inline RT and lighting passes zero the PSO.
    #[inline]
    fn prepare_work(&mut self, pipe: Pipe, bits: u64) {
        if self.active.is_some_and(|last| last != pipe || self.state == 0)
            || self.transfers != self.tracker.transfers || bits & engine::CALL_BACK != 0
        {
            // Forgetting an address does not end a static CBV's execution interval.
            self.release_for_write(None);
            self.reset_list_state();
        } else if !self.dedup && pipe == Pipe::Graphics {
            self.reset_draw_state();
        }
        self.active = Some(pipe);
    }

    /// Records a draw with the state in the context.
    ///
    /// # Safety
    /// See [`Self::begin`].
    pub(crate) unsafe fn draw(&mut self, work: Work) {
        self.vipt.cleared = None;
        // SAFETY: the caller's, all the way down.
        unsafe {
            if !self.begin() {
                return;
            }
            let (bits, before) = self.raised(Pipe::Graphics);
            if before & engine::SHARED != 0 {
                self.put(at::DISPATCH_BITS, ctx!(self, at::DISPATCH_BITS, u64) | engine::SHARED);
            }
            self.note_tables(0, bits);
            self.prepare_work(Pipe::Graphics, bits | before);
            if bits & engine::TARGETS != 0 {
                self.targets_of = None;
            }
            self.put(at::WORKED, 1u8);
            self.barriers();
            self.tracker.restore_uavs();
            self.tracker.others();
            let r = self.shared();
            let Some(made) = self.graphics_program(bits) else {
                r.counts.left_out.fetch_add(1, Relaxed);
                self.write_down(Pipe::Graphics, "LEFT OUT (no pipeline)", None, None, None);
                return;
            };
            // A lamp capture can reopen the list. Bind all draw state on the surviving list.
            let lamp = if vipt::open() { self.vipt_lamps() } else { None };
            if self.open.is_none() {
                return;
            }
            self.active = Some(Pipe::Graphics);
            let held = if self.opt2 { None } else { self.list() };
            let list = held.as_ref();
            if let Err(why) = self.bind_targets(list) {
                r.why(&why);
                r.counts.left_out.fetch_add(1, Relaxed);
                self.write_down(Pipe::Graphics, "LEFT OUT (targets)", None, None, None);
                return;
            }
            let (made, quad) = made;
            if trail::on()
                && let (Some(open), Some((_, program))) = (&self.open, &self.program)
            {
                let [_, vertex, pixel] = program.hashes();
                trail::program(open, true, pixel.or(vertex).or(program.mesh()).unwrap_or(0));
            }
            if crash::on() || clock::running().is_some() {
                self.mark_draw();
            }
            let role = self.role();
            let mut fixed = self.fixed_state(list, made, work);
            if role == Some(Role::MirrorSky) && fixed.is_some()
                && let Some(cmd) = self.list() && self.light_mirror(&cmd)
            {
                self.reset_list_state();
                self.active = Some(Pipe::Graphics);
                fixed = self.bind_targets(list).ok().and_then(|()| self.fixed_state(list, made, work));
            }
            let Some(work) = fixed else {
                r.counts.left_out.fetch_add(1, Relaxed);
                self.write_down(Pipe::Graphics, "LEFT OUT (state)", None, None, None);
                return;
            };
            if let Some(kind_of) = lamp {
                self.vipt_lamps_drawn(work, kind_of);
            }
            if !self.arguments(list, Pipe::Graphics, made, quad) {
                r.counts.left_out.fetch_add(1, Relaxed);
                self.write_down(Pipe::Graphics, "LEFT OUT (arguments)", None, None, None);
                return;
            }
            if matches!(work, Work::Indirect { .. }) && window_fence(self.hashes()[2], window_fence_enabled) {
                self.wait(Wait::WINDOWS);
            }
            if waits_for_blocks(self.hashes(), false) {
                self.tracker.memory();
            }
            let Some(cmd) = commands(&self.open, list) else { return };
            self.tracker.emit_said(cmd);
            let counted = if listing::on() {
                if matches!(work, Work::Groups { .. } | Work::Indirect { kind: 3, .. }) && let Some(cmd) = self.list() {
                    self.keep_draw(&cmd, made, work);
                }
                commands(&self.open, list).and_then(|cmd| listing::count(cmd))
            } else {
                None
            };
            let mut drawn = true;
            let proof = if prove::on() && quad == 0xf {
                self.list().map(|cmd| self.prove(&cmd, Pipe::Graphics, made, prove::Call::Draw(work)))
            } else { None };
            let Some(cmd) = commands(&self.open, list) else { return };
            self.gives();
            if !self.compute_queue && shading_rate::enabled() {
                let requested = super::objects::List::shading_rate_of(self.token);
                shading_rate::apply(cmd, requested, &mut self.shading_rate);
            }
            let began = slow::begins();
            match work {
                Work::Vertices { count, instances, first } => cmd.DrawInstanced(count, instances, first, 0),
                Work::Indices { count, instances, first, base } => cmd.DrawIndexedInstanced(count, instances, first, base, 0),
                Work::Groups { count } => cmd.DispatchMesh(count.min(PART), 1, 1),
                Work::Indirect { kind, address } => drawn = self.indirect(list, kind, address),
            }
            if let Some(began) = began {
                timed_call(began, || format!("to draw with {} ({work:?})", made.past()));
            }
            if let Some(proof) = proof && let Some(cmd) = self.list() {
                self.proved(&cmd, proof);
            }
            if let Some(n) = counted && let Some(cmd) = commands(&self.open, list) {
                listing::counted(cmd, n);
            }
            if !drawn {
                return;
            }
            if listing::on() || listing::watches() {
                self.log_draw(work, made, quad, counted);
            }
            self.worked = true;
            let mesh = matches!(work, Work::Groups { .. } | Work::Indirect { kind: 3, .. });
            let indexed = matches!(work, Work::Indices { .. } | Work::Indirect { kind: 1, .. });
            self.tracker.shaders(true, !mesh && self.vertex_count != 0, indexed, matches!(work, Work::Indirect { .. }), &made.plan);
            self.tally.draws += 1;
            self.given_draw(&work, made);
            if rr::on() {
                self.tell_of_rays(Pipe::Graphics);
            }
            if role == Some(Role::MirrorColours) {
                self.note_mirror(&made.plan);
            }
            if raw::goes() {
                self.follow_raw(Pipe::Graphics, None);
            }
        }
    }

    /// What an entry of a table of the last draw or dispatch says, by the table's place among the root's parameters.
    ///
    /// # Safety
    /// See [`Self::begin`]; nothing of the engine's ran since that draw.
    pub(super) unsafe fn says(&mut self, pipe: Pipe, slot: u8, entry: u32) -> Option<Says> {
        // SAFETY: the caller's.
        unsafe { self.record_at(pipe, slot, entry).and_then(|record| self.r.views.read(record)) }
    }

    /// The bytes such an entry shows, constants as well as a buffer of any kind: the title's address, and how many.
    ///
    /// # Safety
    /// As [`Self::says`].
    pub(crate) unsafe fn bytes_at(&mut self, pipe: Pipe, slot: u8, entry: u32) -> Option<(u64, u64)> {
        // SAFETY: the caller's.
        unsafe { self.record_at(pipe, slot, entry).and_then(|record| self.r.views.own_bytes_shown(record)) }
    }

    pub(super) unsafe fn record_at(&mut self, pipe: Pipe, slot: u8, entry: u32) -> Option<u64> {
        // SAFETY: the caller's.
        unsafe {
            let i = pipe.roots(self.ctx)?.table_at(slot)?;
            let record = self.cell(usize::from(pipe != Pipe::Graphics), i, entry).record;
            (record != 0).then_some(record)
        }
    }

    /// The record and already resolved heap slot, including a borrowed ready-table view.
    /// Unlike record_at, distinguish an empty entry from a missing table or an out-of-range index.
    ///
    /// # Safety
    /// As [`Self::says`].
    pub(super) unsafe fn bound_entry(&mut self, pipe: Pipe, slot: u8, entry: u32) -> Option<(u64, u32)> {
        // SAFETY: the caller's, for the current layout and its cells.
        unsafe {
            let roots = pipe.roots(self.ctx)?;
            let i = roots.table_at(slot)?;
            let n = usize::from(pipe != Pipe::Graphics);
            let table = &self.tables[n][i];
            let layout = roots.layout(i)?;
            let size = layout.size();
            if table.layout != layout.address() || (size != 0 && entry >= size) {
                return None;
            }
            if table.ready != 0 {
                table.place(entry)?;
            } else {
                table.cells.get(entry as usize)?;
            }
            let cell = self.cell(n, i, entry);
            Some((cell.record, cell.slot))
        }
    }

    /// The programs of the last draw or dispatch: compute, vertex, pixel.
    pub(super) fn hashes(&self) -> [Option<u64>; 3] {
        self.program.as_ref().map_or([None; 3], |(_, p)| p.hashes())
    }

    /// The depth texture that is bound.
    pub(super) fn bound_depth(&self) -> Option<Arc<Tex>> {
        self.bound.iter().map(|b| &b.tex).find(|t| t.depth()).cloned()
    }

    /// The engine's context.
    pub(super) fn ctx(&self) -> usize {
        self.ctx
    }

    /// Read the constants bound by arguments() for this invocation. A stale descriptor, a substitute
    /// buffer we cannot inspect or a short view leaves the original dispatch alone.
    unsafe fn resolve_height(&mut self, pipe: Pipe, made: &Made, groups: [u32; 3]) -> Option<u32> {
        if !self.program.as_ref()?.1.is_usual(made) || self.first_group != 0 || self.first_word.is_some() {
            return None;
        }
        let [stage] = &made.plan.stages[..] else { return None };
        let cbv = stage.cbvs.iter().find(|v| (v.slot, v.entry) == (1, 28))?;
        if self.sets[1].bound_mask & (1 << cbv.param) == 0 {
            return None;
        }
        let va = *self.sets[1].values.get(cbv.param as usize)?;
        // SAFETY: the engine's current table, immediately after binding it.
        let (at, size) = unsafe { Views::constants_at(self.record_at(pipe, 1, 28)?) }?;
        if size < 24 || at == 0 || va == 0 || va == self.r.nothing.va {
            return None;
        }
        let space = &self.r.space;
        let address = space.title_address(at);
        let tables = &self.r.views.tables;
        let mut size = [0.0f32; 2];
        if va == space.va(address) {
            // SAFETY: engine constants are stable for the dispatch. Space checks each granule.
            if !unsafe { space.read(address.checked_add(16)?, size.as_mut_ptr().cast(), 8) } {
                return None;
            }
        } else {
            // A list-local aligned or padded copy. Inspect the copy that the shader actually reads.
            let offset = va.checked_sub(tables.va)?;
            if offset.checked_add(24)? > tables.bytes {
                return None;
            }
            // SAFETY: eight bytes inside the mapped copy kept for this list.
            size = unsafe { get(tables.cpu + offset as usize + 16) };
        }
        resolve_rows(groups, size)
    }

    /// Records a dispatch with the state in the context; `indirect`: the card reads the numbers of groups at a title address.
    ///
    /// # Safety
    /// See [`Self::begin`].
    pub(crate) unsafe fn dispatch(&mut self, groups: [u32; 3], indirect: Option<u64>) {
        // SAFETY: the caller's, all the way down.
        unsafe {
            if !self.begin() {
                return;
            }
            let pipe = if self.compute_queue { Pipe::Async } else { Pipe::Compute };
            let (bits, before) = self.raised(pipe);
            // Consume even if this dispatch later fails pipeline or argument setup.
            let cleared = self.vipt.cleared.take();
            if pipe == Pipe::Compute && before & engine::SHARED != 0 {
                self.put(at::DRAW_BITS, ctx!(self, at::DRAW_BITS, u64) | engine::SHARED);
            }
            self.note_tables(1, bits);
            self.seen = None;
            if pipe == Pipe::Compute && raw::goes() && !self.mirrors_seen(pipe) {
                return;
            }
            self.prepare_work(pipe, bits | before);
            self.put(at::WORKED, 1u8);
            self.barriers();
            self.tracker.restore_uavs();
            let r = self.shared();
            let program: usize = ctx!(self, at::PROGRAM);
            // (A program whose pipeline the engine has not made yet has another number there.)
            let object = if program == 0 || get::<u64>(program + 0x50) & 0x300_0000_0000_0000 == 0x200_0000_0000_0000 { 0 } else { get::<usize>(program + 0x120) };
            let made = self.program_of(object).and_then(|p| self.ready_on_list(p, false));
            let Some(mut made) = made else {
                r.counts.left_out.fetch_add(1, Relaxed);
                self.write_down(pipe, "LEFT OUT (no pipeline)", None, None, None);
                return;
            };
            self.first_word = None;
            self.lamps = Default::default();
            if (raw::armed() || raw_shadows::asked())
                && let Some(hash) = self.hashes()[0]
            {
                let mut form = raw::form(hash, &r.programs);
                if raw_shadows::asked() {
                    match self.shadows.does(hash, &r.programs, r.space.frames()) {
                        Does::AsBefore => {}
                        Does::Nothing => return self.write_down(pipe, "LEFT OUT (raw shadows)", None, None, None),
                        Does::Told => self.lamps.raw = true,
                        Does::Raw(word) => (form, self.first_word) = (pack::RAW_SHADOWS, word),
                    }
                }
                match if form == 0 { None } else { r.programs.second(hash, form) } {
                    Some(second) => made = second,
                    None => self.first_word = None,
                }
            }
            if trail::on()
                && let (Some(open), Some(hash)) = (&self.open, self.hashes()[0])
            {
                trail::program(open, false, hash);
            }
            if clock::running().is_some() || crash::on() {
                self.mark_dispatch(object);
            }
            let ours = if vipt::open() { self.vipt_before(pipe) } else { None };
            // VIPT may have submitted the original list and reopened graphics for this dispatch.
            // Capture even the non-OPT2 explicit handle only after that handoff.
            if self.open.is_none() {
                return;
            }
            let held = if self.opt2 { None } else { self.list() };
            let list = held.as_ref();
            let hash = self.hashes()[0];
            // Keep binding, transitions and all post-dispatch hooks (including RR camera capture).
            let prune = if vipt::open() { self.vipt_skip(pipe, made, cleared.as_ref(), groups, indirect) } else { None };
            if indirect.is_some() && hash.is_some_and(raw_shadows::lamp_trace) && lamp_fence_enabled() {
                // Both stages are legal on a compute queue. Queue this before either
                // emit_said below, including when no cutting is needed.
                self.tracker.wait(LAMP_TILES);
            }
            let mut parts = parts::of(&made.plan, hash, indirect.is_none().then_some(groups[0]));
            let (mut cut, mut pairs) = (None, 0);
            if prune.is_none() && (parts > 1 || made.paired)
                && let Some(address) = indirect
            {
                // (What wrote the numbers is over before they are read here: a wait for the numbers is one for shaders too, [`Wait::of`].)
                let Some(cmd) = commands(&self.open, list) else { return };
                self.tracker.emit_said(cmd);
                cut = self.cut(list, address, made.paired);
                if cut.is_none() {
                    parts = 1;
                } else if made.paired {
                    (parts, pairs) = (parts.div_ceil(2), parts::PAIRED);
                }
            }
            self.first_group = pairs;
            super::lives::begins_dispatch();
            if !self.arguments(list, pipe, made, 0) {
                r.counts.left_out.fetch_add(1, Relaxed);
                self.write_down(pipe, "LEFT OUT (arguments)", None, None, None);
                return;
            }
            self.dispatched(pipe, made, hash, groups[0], indirect);
            self.writes_depth(pipe, groups, indirect.is_none());
            if sums_exposure(self.hashes()[0]) {
                self.wait(Wait::SUMS);
            }
            if waits_for_blocks(self.hashes(), true) {
                self.tracker.memory();
            }
            let Some(cmd) = commands(&self.open, list) else { return };
            self.tracker.emit_said(cmd);
            let role = self.role();
            if role == Some(Role::Misses) && self.misses_nothing(pipe) {
                // (A clear of ours, which the engine's waits do not speak of.)
                self.tracker.memory();
                let Some(cmd) = self.list() else { return };
                self.tracker.emit(&cmd);
                self.reflect_nothing(&cmd, pipe);
                self.tracker.memory();
                self.worked = true;
                r.counts.left_out.fetch_add(1, Relaxed);
                self.write_down(pipe, "LEFT OUT (no rays)", None, None, None);
                return;
            }
            let proof = if prove::on() {
                self.list().map(|cmd| self.prove(&cmd, pipe, made, prove::Call::Groups(groups, indirect)))
            } else { None };
            // Proofs dispatch the 8x4 reference with the engine's original groups. Only our direct call changes.
            let mut groups = groups;
            if r.trim_34fb && self.hashes()[0] == Some(GI_RESOLVE) && indirect.is_none() && parts == 1
                && let Some(rows) = self.resolve_height(pipe, made, groups)
            {
                groups[1] = rows;
                self.tally.trimmed_34fb += 1;
            }
            self.gives();
            let began = slow::begins();
            match (prune, indirect) {
                (Some(category), _) => {
                    let counts = &vipt::HERE.counts;
                    counts.count(&counts.pruned[category]);
                    // A skipped dispatch cannot overwrite the proof. Keep it for
                    // consecutive empty calls only; other writes invalidate it.
                    if category == 1 || (category == 0 && indirect.is_some()) {
                        self.vipt.cleared = cleared;
                    }
                }
                _ if parts > 1 || cut.is_some() => {
                    for part in 0..parts {
                        self.first_group = part * PART | pairs;
                        if part > 0 {
                            self.arguments(list, pipe, made, 0);
                        }
                        let Some(cmd) = commands(&self.open, list) else { return };
                        match cut {
                            Some(at) => cmd.ExecuteIndirect(&r.signatures[2], 1, &r.parts.numbers, Parts::place(at, part), None, 0),
                            None => cmd.Dispatch((groups[0] - part * PART).min(PART), groups[1].min(PART), groups[2].min(PART)),
                        }
                    }
                    self.first_group = 0;
                    self.tally.in_parts += 1;
                    self.tally.indirect += u64::from(cut.is_some());
                }
                // (More than that Direct3D does not run at all.)
                (None, None) => {
                    let Some(cmd) = commands(&self.open, list) else { return };
                    cmd.Dispatch(groups[0].min(PART), groups[1].min(PART), groups[2].min(PART));
                }
                (None, Some(address)) => {
                    if !self.indirect(list, 2, address) {
                        return;
                    }
                }
            }
            if let Some(began) = began {
                timed_call(began, || format!("to dispatch {} ({pipe:?}, {indirect:x?})", made.past()));
            }
            if let Some(proof) = proof && let Some(cmd) = self.list() {
                self.proved(&cmd, proof);
            }
            if listing::on() || listing::watches() {
                self.log_dispatch(pipe, groups, indirect, made);
            }
            self.worked = true;
            self.tracker.shaders(false, false, false, indirect.is_some(), &made.plan);
            self.tally.dispatches += 1;
            self.given_dispatch(pipe, made, &groups, indirect.is_some());
            if rr::on() {
                self.tell_of_rays(pipe);
            }
            if super::pt::is_active() {
                super::pt::sun::capture(self, pipe);
            }
            if let Some(role) = role {
                // light_measured binds table 1, entry 3 by address as a root UAV.
                // It can decode a buffer record even without creating a UAV view.
                if role == Role::Measures && r.buffers.has_shadows()
                    && let Some(record) = self.record_at(pipe, 1, 3)
                    && let Some((address, bytes)) = r.views.own_bytes_shown(record)
                {
                    r.buffers.invalidate(address, bytes);
                }
                if let Some(cmd) = self.list() {
                    self.follow(&cmd, pipe, &made.plan, role);
                }
            }
            if raw::goes() && !(ours.is_some() && self.vipt_mirrors()) {
                self.follow_raw(pipe, indirect);
            }
            // (Last: ours go over what is there, and over what was done to it.)
            if let Some(ours) = ours {
                self.vipt_behind(pipe, ours);
            }
            self.smooth(pipe);
        }
    }

    /// In front of the dispatch that lights what rays met: what it is shown of the last picture ([`raw_seen`]). `false`: there is no list any more.
    ///
    /// # Safety
    /// As [`Self::dispatch`], in front of it.
    unsafe fn mirrors_seen(&mut self, pipe: Pipe) -> bool {
        // SAFETY: the caller's, all the way down.
        unsafe {
            let program: usize = ctx!(self, at::PROGRAM);
            if program == 0 || get::<u64>(program + 0x50) & 0x300_0000_0000_0000 == 0x200_0000_0000_0000 {
                return true;
            }
            let object = get::<usize>(program + 0x120);
            if object == 0 || self.program_of(object).is_none() || self.hashes()[0] != Some(raw_seen::LIT) {
                return true;
            }
            let Some(roots) = pipe.roots(self.ctx) else { return true };
            for i in 0..roots.tables.len() {
                self.table(pipe, 1, i, &roots);
            }
            let there = self.seen_steady(pipe);
            if !self.begin() {
                return false;
            }
            if let Some((textures, picture)) = there {
                let slot = self.ring_slots(1);
                self.r.views.picture(slot, &picture);
                self.seen = Some(raw_seen::Instead { textures, slot });
            }
            true
        }
    }

    /// What the dispatch that comes does to depth textures, if it is known better than the title's barriers say it ([`layouts::known`]).
    ///
    /// # Safety
    /// As [`Self::dispatch`], in front of it.
    #[inline]
    unsafe fn writes_depth(&mut self, pipe: Pipe, groups: [u32; 3], counted: bool) {
        self.tracker.others();
        let Some((entries, texels)) = self.hashes()[0].and_then(layouts::known) else { return };
        if !layouts::knows() {
            return;
        }
        // layouts::known names at most two depth views. Keep both planes of
        // the same texture together, even if the entries name different views.
        let mut found: [Option<(Arc<Tex>, [Writes; 2])>; 2] = [None, None];
        for &entry in entries {
            // SAFETY: the caller's.
            let Some(Says::Unordered { resource, desc }) = (unsafe { self.says(pipe, 1, entry) }) else { continue };
            let Some(tex) = self.r.textures.get(resource.object).filter(|t| t.has_beside()) else { continue };
            let Some((_, part)) = tex.view(desc.as_ref(), true) else { continue };
            let all = counted && texels != 0 && [tex.title.width as u32, tex.title.height].iter().zip(groups).all(|(&size, n)| u64::from(n) * u64::from(texels) >= u64::from(size));
            // Unknown coverage is conservative if a future plan names more.
            let Some(slot) = found.iter_mut().find(|f| f.as_ref().is_none_or(|f| f.0.id == tex.id)) else { return };
            slot.get_or_insert_with(|| (tex, Default::default())).1[part.plane as usize] = if all { Writes::All } else { Writes::Some };
        }
        found.iter().flatten().for_each(|(tex, does)| self.tracker.does(tex, *does));
    }

    /// The work of a draw begins: into these targets, and by these programs if that is asked for.
    #[cold]
    fn mark_draw(&mut self) {
        if crash::on() {
            let names = self.program.as_ref().map(|(_, p)| p.names()).unwrap_or_default();
            self.crumb(|| format!("draw {names}"));
        }
        if self.marks_draw() {
            return;
        }
        if let Some(clock) = clock::running()
            && let Some(open) = &mut self.open
        {
            let mut kind = DefaultHasher::new();
            let by_program = clock::wanted() > 1;
            (self.targets_of, by_program.then_some(self.object)).hash(&mut kind);
            let (bound, program) = (&self.bound, &self.program);
            clock.mark(open, kind.finish() | 1 << 63, || {
                let to: Vec<String> = bound.iter().map(|b| b.says()).collect();
                let names = program.as_ref().filter(|_| by_program).map(|(_, p)| p.names()).unwrap_or_default();
                format!("draws {names} to [{}]", to.join(" "))
            });
        }
    }

    #[cold]
    fn mark_dispatch(&mut self, object: usize) {
        let Some(open) = &mut self.open else { return };
        let name = || self.program.as_ref().map(|(_, p)| p.names()).unwrap_or_default();
        if crash::on() {
            crash::mark(open, name());
        }
        if let Some(clock) = clock::running() {
            if tap::marks_dispatch(clock, open, self.program.as_ref().map(|(_, p)| p.hashes()[0]), name) {
                return;
            }
            clock.mark(open, object as u64, name);
        }
    }

    /// Cuts the numbers of groups at a title address into parts: where those lie. The arguments of the engine's dispatch come after it.
    unsafe fn cut<'a>(&mut self, list: impl Into<Commands<'a>>, address: u64, pairs: bool) -> Option<u64> {
        let list = list.into();
        let r = self.shared();
        let address = r.space.title_address(address);
        self.reach("arguments of the card's", address, 12);
        let from = if self.recorder_opt {
            // The window and shown allocation both retain the resource's VA.
            r.space.buffer_place(address)?.3
        } else {
            let (buffer, at) = r.space.place(address)?;
            // SAFETY: a live buffer; the caller's list.
            unsafe { buffer.GetGPUVirtualAddress() + at }
        };
        // Split lamp shadow and reflection dispatches bypass indirect(). The cutter reads
        // the original uint3, even though ExecuteIndirect reads only our private copy.
        if let Some(touch) = self.touch() && track_helper_reads() {
            touch.bytes(from, 12, false);
        }
        // SAFETY: the caller's list and the same live argument buffer.
        let cut = unsafe { r.parts.cut(commands(&self.open, list)?, from, pairs) };
        self.tracker.cut_arguments();
        self.state = 0;
        self.sets[1].anew(0);
        Some(cut)
    }

    unsafe fn indirect<'a>(&mut self, list: impl Into<Commands<'a>>, kind: usize, address: u64) -> bool {
        let list = list.into();
        let r = self.shared();
        let address = r.space.title_address(address);
        self.reach("arguments of the card's", address, 20);
        let place = if self.recorder_opt && self.has_touch() {
            r.space.buffer_place(address).map(|(buffer, at, _, va)| (buffer, at, Some(va)))
        } else {
            r.space.place(address).map(|(buffer, at)| (buffer, at, None))
        };
        let Some((buffer, at, va)) = place else {
            r.why("arguments of the card's outside the space");
            return false;
        };
        if let Some(touch) = self.touch() {
            touch.bytes(va.unwrap_or_else(|| r.space.va(address)), 20, false);
        }
        let Some(cmd) = commands(&self.open, list) else { return false };
        // SAFETY: a live buffer, a signature of ours; the caller's list.
        unsafe { cmd.ExecuteIndirect(&r.signatures[kind], 1, buffer, at, None, 0) };
        self.tally.indirect += 1;
        true
    }

    /// The list reads bytes of the title's: for [`overlap`].
    pub(super) fn reads_at(&mut self, address: u64, len: u64) {
        let va = self.r.space.va(address);
        if let Some(touch) = self.touch().filter(|_| address != 0) {
            touch.bytes(va, len, false);
        }
    }

    /// The card writes there what was asked of it: what its clock says, answers to queries, how large structures are.
    pub(super) fn answers_at(&mut self, address: u64, len: u64) {
        self.vipt.cleared = None;
        // Both ResolveQueryData and compacted-size copies write Space directly.
        self.r.buffers.invalidate(address, len);
        let va = self.r.space.va(address);
        if let Some(touch) = self.touch().filter(|_| address != 0) {
            touch.asks = true;
            touch.bytes(va, len, true);
        }
    }

    /// The open list only has the card's clock and the like (`asks`), or only copies.
    fn is_all(&self, asks: bool) -> bool {
        self.open.as_ref().and_then(|o| o.touch.as_deref()).is_some_and(|t| t.is_all(asks))
    }

    /// While the end of a frame runs beside the next one copies and the card's clock (`asks`) do not come into one list, and one of copies goes on from
    /// no other: [`overlap::Touch::is_all`].
    ///
    /// # Safety
    /// See [`Self::begin`].
    pub(super) unsafe fn begin_apart(&mut self, asks: bool) -> bool {
        if overlap::live() && (self.is_all(!asks) || !asks && self.open.is_none() && self.tracker.carried()) {
            self.end();
        }
        // SAFETY: the caller's.
        unsafe { self.begin() }
    }

    /// Sees to it that memory stands behind bytes named by an address alone.
    #[inline]
    fn reach(&self, who: &'static str, address: u64, len: u64) {
        super::lives::reaches(who, address, len);
        if address != 0 && !self.r.space.backed(address, len) {
            self.back_missing(who, address, len);
        }
    }

    #[cold]
    fn back_missing(&self, who: &'static str, address: u64, len: u64) {
        if let Err(why) = self.r.space.show(address, len, Wants::Always(who)) {
            let reason = format!("an address without memory: {}", why.split(" at ").next().unwrap_or(&why));
            self.r.why_of(&reason, || why);
        }
    }

    #[cold]
    unsafe fn log_draw(&mut self, work: Work, made: &Made, quad: u32, counted: Option<u32>) {
        if listing::on() {
            let (what, from) = match work {
                Work::Vertices { count, instances, first } => (format!("draw {count} x {instances} from {first}"), None),
                Work::Indices { count, instances, first, base } => (format!("indexed {count} x {instances} from {first} base {base}"), None),
                Work::Groups { count } => (format!("mesh {count}"), None),
                Work::Indirect { kind, address } => (format!("{} at {address:#x}", ["draw", "indexed", "", "mesh"][kind]), Some((kind, address))),
            };
            // SAFETY: the draw just ran on this list with these arguments.
            unsafe { self.write_down(Pipe::Graphics, &what, from, Some((made, quad)), counted) };
        }
        if listing::watches() {
            // SAFETY: the draw's bindings are still current.
            unsafe { self.tell_of_writes(Pipe::Graphics, made, &format!("{work:?}")) };
        }
    }

    #[cold]
    unsafe fn log_dispatch(&mut self, pipe: Pipe, groups: [u32; 3], indirect: Option<u64>, made: &Made) {
        if listing::on() {
            let what = indirect.map_or_else(|| format!("dispatch {} {} {}", groups[0], groups[1], groups[2]), |a| format!("dispatch at {a:#x}"));
            // SAFETY: the dispatch just ran on this list with these arguments.
            unsafe { self.write_down(pipe, &what, indirect.map(|a| (2, a)), Some((made, 0)), None) };
        }
        if listing::watches() {
            // SAFETY: the dispatch's bindings are still current.
            unsafe { self.tell_of_writes(pipe, made, &format!("{groups:?} {indirect:x?}")) };
        }
    }

    /// Writes a call down, if the frame is ([`listing`]): just behind the call.
    ///
    /// # Safety
    /// As [`Self::draw`].
    #[cold]
    unsafe fn write_down(&mut self, pipe: Pipe, call: &str, from: Option<(usize, u64)>, made: Option<(&Made, u32)>, counted: Option<u32>) {
        if made.is_none() { crate::journal::left_out(call) }
        if !listing::on() {
            return;
        }
        let r = self.shared();
        let Some(list) = self.list() else { return };
        let mut what = format!(
            "{} {:x} {} {call}",
            match pipe {
                Pipe::Graphics => "G",
                Pipe::Compute => "C",
                Pipe::Async => "A",
            },
            self.ctx,
            self.program.as_ref().map_or_else(|| "?".to_owned(), |(_, p)| p.names()),
        );
        if pipe == Pipe::Graphics {
            let to: Vec<String> = self.bound.iter().map(|b| b.says()).collect();
            what.push_str(&format!(" TO [{}]", to.join(" ")));
        }
        // SAFETY: the caller's.
        unsafe {
            if let (Some((made, quad)), Some(roots)) = (made, pipe.roots(self.ctx)) {
                if pipe == Pipe::Graphics && quad != 0xf {
                    what.push_str(&format!(" QUAD {quad:x}"));
                }
                let n = usize::from(pipe != Pipe::Graphics);
                let (_, _, shader, unordered) = pipe.values();
                let plan = &made.plan;
                let looked = self.program.as_ref().is_some_and(|(_, p)| listing::wanted(&p.names()));
                let mut bytes = String::new();
                if looked {
                    for stage in &plan.stages {
                        let views = [("t", &stage.srvs), ("u", &stage.uavs)];
                        let views = views.iter().flat_map(|(l, runs)| runs.iter().flat_map(|run| &run.views).map(move |(_, v)| (*l, v.slot, v.entry)));
                        let plain = stage.cbvs.iter().map(|v| ("b", v.slot, v.entry)).chain(stage.raw_srvs.iter().map(|v| ("r", v.slot, v.entry)));
                        for (letter, slot, entry) in plain.chain(views) {
                            let Some(i) = roots.table_at(slot) else { continue };
                            let record = self.cell(n, i, entry).record;
                            if let Some((address, len)) = r.views.bytes_shown(record) {
                                bytes.push_str(&format!("{letter}{slot}.{entry} at {address:#x}, {len:#x} bytes\n"));
                                bytes.push_str(&r.bytes_at(address, len));
                            }
                        }
                        for (letter, all, (first, count), values) in [("T", &stage.root_srvs, roots.shader, shader), ("U", &stage.root_uavs, roots.unordered, unordered)] {
                            for v in all {
                                let i = v.slot.wrapping_sub(first);
                                let address = if i < count { r.space.title_address(ctx!(self, values + 8 * usize::from(i))) } else { 0 };
                                bytes.push_str(&format!("{letter}{} at {address:#x}\n", v.slot));
                                bytes.push_str(&r.bytes_at(address, LOOKED));
                            }
                        }
                    }
                }
                for stage in &plan.stages {
                    for v in &stage.cbvs {
                        what.push_str(&format!(" b{}.{}={}", v.slot, v.entry, self.of_entry(n, &roots, v.slot, v.entry)));
                    }
                    for v in &stage.raw_srvs {
                        what.push_str(&format!(" r{}.{}={}", v.slot, v.entry, self.of_entry(n, &roots, v.slot, v.entry)));
                    }
                    for (letter, runs) in [("t", &stage.srvs), ("u", &stage.uavs)] {
                        for (_, v) in runs.iter().flat_map(|run| &run.views) {
                            what.push_str(&format!(" {letter}{}.{}={}", v.slot, v.entry, self.of_entry(n, &roots, v.slot, v.entry)));
                        }
                    }
                    for (letter, all, (first, count), values) in [("T", &stage.root_srvs, roots.shader, shader), ("U", &stage.root_uavs, roots.unordered, unordered)] {
                        for v in all {
                            let i = v.slot.wrapping_sub(first);
                            let address = if i < count { r.space.title_address(ctx!(self, values + 8 * usize::from(i))) } else { 0 };
                            what.push_str(&format!(" {letter}{}={address:#x}", v.slot));
                        }
                    }
                    for s in &stage.structures {
                        let at = roots.table_at(s.slot).and_then(|i| self.structure_named(n, i, s.entry)).unwrap_or(0);
                        what.push_str(&format!(" S{}.{}={at:#x}", s.slot, s.entry));
                    }
                }
                // (What a program takes by its number alone, which hand-written ones do: whether it reads or writes there only it knows.)
                for &(slot, entry) in &plan.slot_entries {
                    what.push_str(&format!(" n{slot}.{entry}={}", self.of_entry(n, &roots, slot, entry)));
                }
                if looked {
                    let from: Vec<String> = super::hooks::base().map(engine::callers).unwrap_or_default().iter().map(|at| format!("+{at:x}")).collect();
                    listing::look(&format!("{}.{} {what}\ncalled from {}", self.number, self.calls, from.join(" < ")), &bytes);
                    // Its buffers whole, as they are behind it.
                    let names: String = self.program.as_ref().map(|(_, p)| p.names()).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join("+");
                    for stage in &plan.stages {
                        for (letter, runs) in [("t", &stage.srvs), ("u", &stage.uavs)] {
                            for (_, v) in runs.iter().flat_map(|run| &run.views) {
                                let Some(i) = roots.table_at(v.slot) else { continue };
                                let record = self.cell(n, i, v.entry).record;
                                if let Some((address, len)) = r.views.bytes_shown(record)
                                    && let Some((buffer, at)) = r.space.place(address)
                                {
                                    listing::keep(&list, &r.device, format!("-{names}-{letter}{}.{}.buf", v.slot, v.entry), buffer, at, len);
                                }
                            }
                        }
                    }
                }
            }
            let place = from.and_then(|(kind, address)| r.space.place(r.space.title_address(address)).map(|(b, at)| (kind, b, at)));
            listing::say(self.number, self.calls, what, &list, place, counted);
        }
        self.calls += 1;
    }

    /// Writes down why the open list ends.
    pub(super) fn says_end(&mut self, why: &'static str) {
        if self.open.is_some() {
            self.note(|| format!("ENDS: {why}"));
        }
    }

    /// Writes down what is neither a draw nor a dispatch.
    fn note(&mut self, what: impl FnOnce() -> String) {
        // (Between two lists the engine says things too: there is nowhere to write them.)
        if listing::on() && let Some(open) = &self.open {
            let list = &open.list;
            // SAFETY: the list that is open.
            unsafe { listing::say(self.number, self.calls, format!("- {:x} {}", self.ctx, what()), list, None, None) };
            self.calls += 1;
        }
    }

    /// Has it logged when the call just recorded writes a texture somebody watches ([`listing::watches`]), or names one by its number alone.
    ///
    /// # Safety
    /// As [`Self::draw`].
    #[cold]
    unsafe fn tell_of_writes(&mut self, pipe: Pipe, made: &Made, call: &str) {
        let mut all: Vec<(u32, String)> = Vec::new();
        if pipe == Pipe::Graphics {
            all.extend(self.bound.iter().map(|b| (b.tex.id, "drawn into".to_owned())));
        }
        // SAFETY: the caller's.
        unsafe {
            let Some(roots) = pipe.roots(self.ctx) else { return };
            let n = usize::from(pipe != Pipe::Graphics);
            let plan = &made.plan;
            let views = plan.stages.iter().flat_map(|s| &s.uavs).flat_map(|run| &run.views).map(|(_, v)| (v.slot, v.entry, "u"));
            for (slot, entry, how) in views.chain(plan.slot_entries.iter().map(|&(slot, entry)| (slot, entry, "n"))) {
                let says = self.of_entry(n, &roots, slot, entry);
                let number = says.strip_prefix("tex").and_then(|t| t.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
                all.extend(number.map(|id| (id, format!("{how}{slot}.{entry}"))));
            }
        }
        let names = || self.program.as_ref().map_or_else(|| "?".to_owned(), |(_, p)| p.names());
        for (id, how) in all.iter().filter(|(id, _)| listing::watched(*id)) {
            tracing::info!("PC renderer: watched: tex{id} {how} in frame {} by {} {call} (list {})", self.r.space.frames(), names(), self.number);
        }
    }

    /// What an entry of a table shows, for people.
    unsafe fn of_entry(&mut self, n: usize, roots: &Roots, slot: u8, entry: u32) -> String {
        let Some(i) = roots.table_at(slot) else { return "no table".into() };
        // SAFETY: the caller's: the record is the engine's, bound now.
        unsafe {
            let c = self.cell(n, i, entry);
            let mut says = self.r.of_record(c.record);
            // (What our slot really shows, where that is not what the record says.)
            if let Some(shown) = self.r.views.shown(c.slot)
                && !says.starts_with(&shown)
            {
                says.push_str(&format!("~{shown}"));
            }
            says
        }
    }

    /// The program of an object of the engine's API. The recorder holds it until the next one is asked for or the segment ends; nobody keeps what
    /// this gives longer than that (another count of it would be another line the threads fight over, see [`Self::shared`]).
    fn program_of<'a>(&mut self, object: usize) -> Option<&'a Program> {
        // SAFETY: as said: `self.program` holds it meanwhile.
        let of = |p: &Arc<Program>| unsafe { &*Arc::as_ptr(p) };
        if object == 0 {
            self.r.counts.not_made.fetch_add(1, Relaxed);
            return None;
        }
        let program = if super::hooks::opt2() {
            // Even consecutive requests can name different objects at a reused
            // address. Revalidate the description, but do not clone a hit again.
            let found = self.recent.get(&self.r.programs, object);
            if let (Some((o, p)), Some(hit)) = (&self.program, found)
                && *o == object && Arc::ptr_eq(p, hit)
            {
                return Some(of(p));
            }
            found.cloned()
        } else {
            if let Some((o, p)) = &self.program && *o == object {
                return Some(of(p));
            }
            self.r.programs.of(object)
        };
        match program {
            Some(p) => {
                let (_, p) = self.program.insert((object, p));
                Some(of(p))
            }
            None => {
                self.r.why("a pipeline object nobody described");
                None
            }
        }
    }

    fn ready_on_list<'a>(&mut self, p: &'a Program, quad: bool) -> Option<&'a Arc<Made>> {
        let (made, checked) = self.r.programs.on_list(p, quad, self.wanted)?;
        self.wanted = Arc::as_ptr(made) as usize;
        self.checked = checked.map(|state| (self.wanted, state));
        Some(made)
    }

    /// The pipeline of the next draw, and its quad mask. (For how long: see [`Self::program_of`].)
    unsafe fn graphics_program<'a>(&mut self, bits: u64) -> Option<(&'a Made, u32)> {
        // SAFETY: the caller's.
        unsafe {
            let r = self.shared();
            let object = r.engine.graphics_pipeline(self.ctx, bits, self.object);
            self.object = object;
            if object == 0 {
                self.program_of(0)?;
            }
            if ctx!(self, at::PIPELINE_WAIT, u8) == 1 {
                // The engine waits here for its own thread that makes the object.
                wait_while(|| get::<i8>(object + 0x1d) >= 0 && ctx!(self, at::PIPELINE_WAIT, u8) != 0);
            }
            let p = self.program_of(get::<usize>(object + 0x38))?;
            let quad = engine::quad_pixels(ctx!(self, at::QUAD_MASK), p.samples, p.sample_mask);
            if quad == Some(0) {
                r.counts.masked.fetch_add(1, Relaxed);
                return None;
            }
            let p = r.programs.for_targets(p, ctx!(self, at::DEPTH, usize) != 0);
            self.bias = p.bias;
            let made = self.ready_on_list(p, quad.is_some())?;
            Some((made, quad.unwrap_or(0xf)))
        }
    }

    /// Binds the context's targets, in their layouts.
    pub(crate) unsafe fn bind_targets<'a>(&mut self, list: impl Into<Commands<'a>>) -> Result<(), String> {
        let list = list.into();
        let r = self.shared();
        let count = ctx!(self, at::TARGET_COUNT, u32).min(8);
        // Compare only live views on a settled pass. The first null terminates
        // the colour list, even if the context still names more targets.
        if self.v2 && self.dedup && self.opt2 && self.transfers == self.tracker.transfers && self.tracker.targets_settled()
            && let Some((bound, colours)) = &self.targets_of
            && *colours <= count && bound[8] == ctx!(self, at::DEPTH, usize)
            && (*colours == count || ctx!(self, at::TARGETS + 8 * *colours as usize, usize) == 0)
            && bound[..*colours as usize].iter().enumerate().all(|(i, &view)| view == ctx!(self, at::TARGETS + 8 * i, usize))
        {
            return Ok(());
        }
        let mut views = [0usize; 9];
        let mut colours = 0;
        for (i, v) in views.iter_mut().enumerate().take(count as usize) {
            *v = ctx!(self, at::TARGETS + 8 * i);
            if *v == 0 {
                break;
            }
            colours += 1;
        }
        views[8] = ctx!(self, at::DEPTH);
        if self.dedup && self.transfers == self.tracker.transfers && self.targets_of == Some((views, colours)) {
            if self.opt2 && self.tracker.targets_settled() {
                return Ok(());
            }
        } else {
            self.targets_of = None;
            self.targets.room();
            self.bound.clear();
            let mut handles = [D3D12_CPU_DESCRIPTOR_HANDLE::default(); 8];
            let mut formats = [0; 8];
            for (i, h) in handles.iter_mut().enumerate().take(colours as usize) {
                // SAFETY: a target view the engine has bound.
                let (tex, t) = unsafe { self.targets.get(&r.textures, views[i], false) }?;
                *h = t.at;
                formats[i] = t.format();
                if colours == 1 {
                    super::laid::drawn_into(&tex.title);
                }
                self.bound.extend(t.with(&tex));
            }
            let depth = match views[8] {
                0 => None,
                v => {
                    // SAFETY: as above.
                    let (tex, t) = unsafe { self.targets.get(&r.textures, v, true) }?;
                    self.bound.extend(t.with(&tex));
                    Some(t.at)
                }
            };
            let cmd = commands(&self.open, list).ok_or("no list for render targets")?;
            // SAFETY: descriptors of our own heaps, read during the call.
            unsafe {
                state_call!(cmd, OMSetRenderTargets(colours, (colours != 0).then_some(handles.as_ptr()), false, depth.as_ref().map(std::ptr::from_ref)));
            }
            self.targets_of = Some((views, colours));
            tap::targets(&self.bound);
            if rr::on() {
                rr::targets(&formats[..colours as usize], &self.bound, r.space.frames());
            }
        }
        self.tracker.bind(&self.bound);
        Ok(())
    }

    /// The viewport, scissor, factors, vertex and index buffers and the topology of a draw; the draw as the card has to make it.
    unsafe fn fixed_state(&mut self, list: Commands<'_>, made: &Made, work: Work) -> Option<Work> {
        let r = self.shared();
        // SAFETY: the caller's; plain settings on a list of ours, with values on our stack.
        unsafe {
            let cmd = commands(&self.open, list)?;
            let logical: [u32; 6] = ctx!(self, at::VIEWPORT);
            let map = self.bound.first().and_then(|b| b.tex.map_layout);
            let viewport = map.map_or(logical, |l| l.viewport(logical));
            let viewport_dirty = self.fixed.viewport != Some(viewport);
            if viewport_dirty {
                self.fixed.viewport = Some(viewport);
                let [x, y, w, h, from, to] = viewport.map(f32::from_bits);
                state_call!(cmd, RSSetViewports(&[D3D12_VIEWPORT { TopLeftX: x, TopLeftY: y, Width: w, Height: h, MinDepth: from, MaxDepth: to }]));
            }
            let pass = ctx!(self, at::SCISSOR);
            if map.is_some() || !self.opt2 || viewport_dirty || self.fixed.pass_scissor != Some(pass) {
                self.fixed.pass_scissor = map.is_none().then_some(pass);
                let [x, y, w, h, ..] = logical.map(f32::from_bits);
                let scissor = engine::scissor(pass, [x, y, w, h]);
                let scissor = map.map_or(scissor, |l| l.scissor(scissor));
                if self.fixed.scissor != Some(scissor) {
                    self.fixed.scissor = Some(scissor);
                    let [left, top, right, bottom] = scissor;
                    state_call!(cmd, RSSetScissorRects(&[RECT { left, top, right, bottom }]));
                }
            }
            let blend: [u32; 4] = ctx!(self, at::BLEND_FACTOR);
            if self.fixed.blend != Some(blend) {
                self.fixed.blend = Some(blend);
                state_call!(cmd, OMSetBlendFactor(Some(&blend.map(f32::from_bits))));
            }
            let stencil = ctx!(self, at::STENCIL, u32) & 0xff;
            if self.fixed.stencil != Some(stencil) {
                self.fixed.stencil = Some(stencil);
                state_call!(cmd, OMSetStencilRef(stencil));
            }
            let bounds = r.engine.depth_bounds(self.ctx).map(f32::to_bits);
            if self.fixed.bounds != Some(bounds) {
                self.fixed.bounds = Some(bounds);
                state_call!(cmd, OMSetDepthBounds(f32::from_bits(bounds[0]), f32::from_bits(bounds[1])));
            }
            if let Work::Groups { .. } | Work::Indirect { kind: 3, .. } = work {
                return Some(work);
            }
            self.vertex_buffers(list);
            let topology: u8 = ctx!(self, at::TOPOLOGY);
            let (card, work) = match (topology, work) {
                (engine::RECTANGLES, w) => (4, rectangles(made.rectangles, w).or_else(|| why(&r, "rectangles drawn in a way we cannot"))?),
                (engine::FAN | engine::QUADS, Work::Vertices { count, instances, first }) => {
                    let (object, count) =
                        if topology == engine::FAN { (r.engine.fan_indices, (count * 3).saturating_sub(6)) } else { (r.engine.quad_indices, count * 6 / 4) };
                    self.index_buffer(list, get::<usize>(object));
                    (4, Work::Indices { count, instances, first: 0, base: first as i32 })
                }
                (engine::FAN | engine::QUADS, _) => why(&r, "fans or quads with indices of their own")?,
                (1..=5, w) => (i32::from(topology), w),
                _ => why(&r, &format!("topology {topology}"))?,
            };
            if self.fixed.topology != Some(card) {
                let cmd = commands(&self.open, list)?;
                self.fixed.topology = Some(card);
                state_call!(cmd, IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY(card)));
            }
            if matches!(work, Work::Indices { .. } | Work::Indirect { kind: 1, .. }) && !matches!(topology, engine::FAN | engine::QUADS) {
                self.index_buffer(list, ctx!(self, at::INDEX));
            }
            Some(work)
        }
    }

    unsafe fn index_buffer(&mut self, list: Commands<'_>, object: usize) {
        // SAFETY: the caller's: an index buffer object of the engine's, or none.
        unsafe {
            let set = if object == 0 {
                (0, 0, false)
            } else {
                let (address, count, stride) = (get::<u64>(object + 0x38), get::<u32>(object + 8), u32::from(get::<u16>(object + 0xc)) & 0xfff);
                let address = self.r.space.title_address(address);
                self.reach("indices", address, u64::from(count) * u64::from(stride));
                (self.input_va(address, u64::from(count) * u64::from(stride)), count * stride, stride == 4)
            };
            if self.fixed.index != Some(set) {
                let Some(cmd) = commands(&self.open, list) else { return };
                self.fixed.index = Some(set);
                let view = D3D12_INDEX_BUFFER_VIEW {
                    BufferLocation: set.0,
                    SizeInBytes: set.1,
                    Format: if set.2 { DXGI_FORMAT_R32_UINT } else { DXGI_FORMAT_R16_UINT },
                };
                state_call!(cmd, IASetIndexBuffer((set.0 != 0).then_some(&raw const view)));
            }
        }
    }

    /// Counts a binding that reaches into spilled heaps.
    #[inline]
    fn count_spilled(&mut self, address: u64, len: u64) {
        let spill = self.r.space.spilled_overlap(address, len);
        if spill > 0 {
            self.tally.spill_binds += 1;
            self.tally.spill_bound_bytes += spill;
        }
    }

    /// Vertex and index data need the same address for the list and its dependency record.
    #[inline]
    fn input_va(&mut self, address: u64, len: u64) -> u64 {
        self.count_spilled(address, len);
        if !self.r.fast_lookup {
            self.reads_at(address, len);
            return self.r.space.va(address);
        }
        let va = self.r.space.va(address);
        if address != 0 && let Some(touch) = self.touch() {
            touch.bytes(va, len, false);
        }
        va
    }

    unsafe fn vertex_buffers(&mut self, list: Commands<'_>) {
        let count = ctx!(self, at::VERTEX_COUNT, u32).min(16) as usize;
        let (mut first, mut last) = (16, 0);
        let mut n = 0;
        for i in 0..count {
            let object: usize = ctx!(self, at::VERTEX + 8 * i);
            // (Places with nothing in them are left out and the rest moves up, as the engine does it.)
            if object == 0 {
                continue;
            }
            let place: u64 = ctx!(self, at::VERTEX_PLACE + 8 * i);
            let (offset, step) = (place >> 32, place as u32);
            // SAFETY: the caller's: a vertex buffer object of the engine's.
            let (address, elements, stride) =
                unsafe { (get::<u64>(object + 0x38), get::<u32>(object + 8), u32::from(get::<u16>(object + 0xc)) & 0xfff) };
            let bytes = u64::from(stride) * u64::from(elements);
            let address = self.r.space.title_address(address) + offset;
            self.reach("vertices", address, bytes.saturating_sub(offset).max(1));
            let view = D3D12_VERTEX_BUFFER_VIEW {
                BufferLocation: self.input_va(address, bytes.saturating_sub(offset)),
                SizeInBytes: bytes.saturating_sub(offset) as u32,
                StrideInBytes: step,
            };
            // A title object may be rewritten at the same address. Compare the
            // resolved view after reach() and overlap accounting, by live slot.
            if n >= self.vertex_count || self.vertices[n] != view {
                first = first.min(n);
                last = n + 1;
                self.vertices[n] = view;
            }
            n += 1;
        }
        self.vertex_count = n;
        if first < last {
            let (first, last) = if self.opt2 { (first, last) } else { (0, n) };
            let Some(cmd) = commands(&self.open, list) else {
                self.vertex_count = 0;
                return;
            };
            // SAFETY: this contiguous changed span is within the sixteen input slots.
            unsafe { state_call!(cmd, IASetVertexBuffers(first as u32, Some(&self.vertices[first..last]))) };
        }
    }

    /// Sets a pipeline, its root signature and everything its plan names. `false`: it cannot run.
    unsafe fn arguments<'a>(&mut self, list: impl Into<Commands<'a>>, pipe: Pipe, made: &Made, quad: u32) -> bool {
        let list = list.into();
        let state = self.checked.take().filter(|&(id, _)| id == std::ptr::from_ref(made) as usize)
            .map(|(_, state)| state).or_else(|| made.state().map(|s| s.as_raw() as usize));
        let (Some(state), Some(signature)) = (state, made.signature.as_ref()) else { return false };
        let n = usize::from(pipe != Pipe::Graphics);
        // SAFETY: the caller's.
        let Some(roots) = (unsafe { pipe.roots(self.ctx) }) else {
            self.r.why("a draw or dispatch without the engine's layout");
            return false;
        };
        // A deferred build needed by a later stage must finish before any stage
        // binds CBVs, since bringing that build inline releases both sets.
        if self.static_cbv && !self.apart.is_empty() && made.plan.stages.iter().any(|s| !s.structures.is_empty()) {
            // SAFETY: as for structure_of, on the current list.
            unsafe { self.traces() };
        }
        let cache = n == 0 && made.plan.reno4.is_none() && self.dedup && self.opt2 && !self.has_touch() && !listing::on() && !prove::on()
            && !(map_resolution::current().is_some() && self.hashes()[2] == Some(map_resolution::COMPOSITE));
        let signature_id = signature.as_raw() as usize;
        // SetPipelineState leaves root bindings intact. A second PSO with the
        // same signature and plan can reuse even the complete argument walk.
        let clean = cache && self.sets[n].signature == signature_id
            && self.sets[n].bound_clean.as_ref().is_some_and(|b| b.matches(self.ctx, &self.tables[0], self.tracker.transfers, &made.plan, &roots, quad));
        if !clean {
            self.sets[n].bound_clean = None;
            for (i, &(layout, _)) in roots.tables.iter().enumerate() {
                // Avoid entering the rebuild path for unchanged bindings. An
                // absent table still needs to clear any previous binding.
                if self.v2 && self.r.fast_lookup {
                    let t = &self.tables[n][i];
                    let current = if layout == 0 { t.run == NONE && t.stamp == 0 } else { t.current(layout, ctx!(self, pipe.values().0 + 8 * i)) };
                    if current {
                        continue;
                    }
                }
                // SAFETY: the caller's.
                unsafe { self.table(pipe, n, i, &roots) };
            }
        }
        if !self.dedup || self.state != state {
            // on_list protects the checked PSO. Keep Made's first-use
            // serialization across recording threads.
            let Some(cmd) = commands(&self.open, list) else { return false };
            let bound = made.set(cmd);
            debug_assert!(bound, "a checked PSO must stay live on its list");
            #[cfg(test)]
            tests::emitted("SetPipelineState");
            self.state = state;
            self.told.forget();
        }
        // (Before anything goes by whether the arguments are the same: two that share a pipeline differ in this alone.)
        if made.listed && !self.tell_bias(list) {
            return false;
        }
        if clean {
            return true;
        }
        let set = &mut self.sets[n];
        if !self.dedup || set.signature != signature_id {
            let Some(list) = commands(&self.open, list) else { return false };
            if set.signature != signature_id {
                set.anew(signature_id);
            } else {
                // Replay every setter, even for successive parts of a dispatch.
                // Immutable CBV uploads can still supply the same bytes and VA.
                set.bound_mask = 0;
                set.src_mask = 0;
                set.system = false;
            }
            // SAFETY: objects that live as long as the pipelines do; a list of ours.
            unsafe {
                if n == 0 { state_call!(list, SetGraphicsRootSignature(signature)) } else { state_call!(list, SetComputeRootSignature(signature)) }
            }
        }
        let plan = &made.plan;
        if let Some(param) = plan.reno4 {
            if commands(&self.open, list).is_none() {
                return false;
            }
            let words = super::hdr::layer_constants();
            let address = if let Some((old, address)) = &self.hdr_upload && *old == words {
                *address
            } else {
                let (offset, dst) = self.room(256, 256);
                // SAFETY: the frame owns these 256 aligned bytes until retirement, as for spilled root words.
                unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), dst, words.len()) };
                let address = self.r.views.tables.va + offset;
                self.hdr_upload = Some((words, address));
                address
            };
            self.set(list, n, param, Kind::Constants, address);
            if let Some(hash) = self.hashes()[if n == 0 { 2 } else { 0 }] {
                super::hdr::layer_bound(hash, &words);
            }
        }
        // SAFETY: the caller's; the tables are up to date.
        unsafe { self.bind(list, pipe, n, &roots, plan, quad) };
        // Descriptor runs always need their upload waits. Don't construct a
        // BoundClean snapshot on a draw that will unconditionally reject it.
        if cache && (!self.v2 || plan.stages.iter().all(|s| s.srvs.is_empty() && s.uavs.is_empty())) {
            self.sets[n].bound_clean = BoundClean::capture(self, plan, roots, quad);
        }
        true
    }

    /// A root signature and everything `plan` names, for a pipeline that is set by the caller and stands beside one of the engine's: what is bound for that
    /// one goes for ours. `plan` stays where it is for good, and names no structures. `false`: the engine has no layout.
    unsafe fn arguments_of(&mut self, pipe: Pipe, signature: &ID3D12RootSignature, plan: &Plan) -> bool {
        let n = usize::from(pipe != Pipe::Graphics);
        // SAFETY: the caller's.
        let Some(roots) = (unsafe { pipe.roots(self.ctx) }) else { return false };
        self.sets[n].bound_clean = None;
        for i in 0..roots.tables.len() {
            // SAFETY: the caller's.
            unsafe { self.table(pipe, n, i, &roots) };
        }
        self.release_for_write(None);
        let Some(list) = commands(&self.open, None) else { return false };
        // SAFETY: a signature that lives as long as the lists that use it; a list of ours.
        unsafe {
            if n == 0 { state_call!(list, SetGraphicsRootSignature(signature)) } else { state_call!(list, SetComputeRootSignature(signature)) }
        }
        self.sets[n].anew(signature.as_raw() as usize);
        // SAFETY: the caller's; the tables are up to date.
        unsafe { self.bind(None, pipe, n, &roots, plan, 0) };
        true
    }

    /// Sets what a plan names, on the signature that is set.
    unsafe fn bind(&mut self, list: Commands<'_>, pipe: Pipe, n: usize, roots: &Roots, plan: &Plan, quad: u32) {
        if let Some(param) = plan.system
            && !self.sets[n].system
        {
            self.sets[n].system = true;
            let value = self.r.views.card(SYSTEM).ptr;
            self.set(list, n, param, Kind::Views, value);
        }
        if self.r.fast_lookup {
            // table() can call back into the engine to resolve lazy views. Snapshot its heap only
            // after that, for the lifetime of these arguments, never across draws or dispatches.
            // SAFETY: the engine's variable, as in table().
            self.views_base = Some(unsafe { get(self.r.engine.views) });
            let _ = self.touch();
        }
        // For just the leading table, Roots::table_at usually takes one
        // comparison. Save building a 64-slot index for that case.
        let index = self.r.fast_lookup && (!self.v2 || roots.tables[1..].iter().any(|t| t.0 != 0));
        let slot_table = SlotTable::new(roots, index);
        for stage in &plan.stages {
            // SAFETY: the caller's.
            unsafe { self.stage(list, pipe, n, &slot_table, plan, stage, quad) };
        }
        self.views_base = None;
    }

    /// Sets the depth bias of the engine's pipeline behind one of ours that has none of its own ([`list_bias`]). `false`: that cannot be, and a shadow
    /// without it would lie on what casts it.
    #[inline]
    fn tell_bias(&mut self, list: Commands<'_>) -> bool {
        let Some(bias) = self.bias else { return false };
        if self.told.has(bias) {
            return true;
        }
        let Some(cmd) = commands(&self.open, list) else { return false };
        if !self.told.tell(cmd, bias) {
            self.r.why("a list without a call for the depth bias");
            return false;
        }
        #[cfg(test)]
        tests::emitted("RSSetDepthBias");
        true
    }

    #[inline]
    fn release_cbvs(&mut self, list: Commands<'_>, n: usize) {
        if self.static_cbv && self.sets[n].cbv_mask != 0 && let Some(cmd) = commands(&self.open, list) {
            self.sets[n].release_cbvs(cmd, n, self.r.nothing.va);
        }
    }

    /// A write outside the engine's draw or dispatch can alias either set.
    #[inline]
    fn release_for_write(&mut self, list: Commands<'_>) {
        self.vipt.cleared = None;
        if !self.compute_queue {
            self.release_cbvs(list, 0);
        }
        self.release_cbvs(list, 1);
    }

    #[inline]
    fn set(&mut self, list: Commands<'_>, n: usize, param: u32, kind: Kind, value: u64) {
        self.sets[n].set(|| commands(&self.open, list), n, param, kind, value, self.static_cbv);
    }

    /// Brings table `i` of a pipe up to date: a ready one of the engine's, or the entries of what is bound to the engine's slots now.
    unsafe fn table(&mut self, pipe: Pipe, n: usize, i: usize, roots: &Roots) {
        let Some(layout) = roots.layout(i) else {
            let t = &mut self.tables[n][i];
            if self.r.fast_lookup {
                if t.run != NONE || t.stamp != 0 {
                    (t.dirty, t.run, t.stamp, t.layout, t.ready) = (true, NONE, 0, 0, 0);
                    t.cells.clear();
                    t.words.clear();
                }
            } else {
                *t = Table { dirty: true, run: NONE, ..Default::default() };
            }
            return;
        };
        let ready: u64 = ctx!(self, pipe.values().0 + 8 * i);
        let r = self.shared();
        let t = &mut self.tables[n][i];
        if t.current(layout.address(), ready) {
            return;
        }
        (t.dirty, t.layout, t.ready) = (false, layout.address(), ready);
        t.words.clear();
        let reuse = self.recorder_opt && ready == 0;
        if !reuse {
            t.cells.clear();
        }
        if ready != 0 {
            // SAFETY: variables of the engine's.
            let (first, delta) = unsafe { (get::<u64>(r.engine.views), get::<u64>(r.engine.views_delta)) };
            let slot = ready.wrapping_sub(delta).wrapping_sub(first) / 32;
            if slot < u64::from(TITLE) {
                (t.run, t.stamp) = (slot as u32, 1 << 40 | slot);
                self.tally.ready += 1;
                return;
            }
            r.why("a ready table outside the engine's heap");
        }
        self.stamps += 1;
        (t.run, t.stamp, t.watched) = (NONE, 2 << 40 | self.stamps, 0);
        // SAFETY: the caller's; a layout of the engine's.
        unsafe {
            let size = layout.size();
            t.cells.resize(size as usize, EMPTY);
            if ready != 0 {
                return;
            }
            if reuse {
                // Only record is live until transient_cell replaces the entire
                // cell. A hole must resolve to EMPTY even after a layout change.
                for c in &mut t.cells {
                    c.record = 0;
                    c.known = false;
                }
            }
            if self.gbuffer_fast {
                super::gbuffer_fast::gather(&r.engine, &r.views, self.ctx, pipe, layout, |entry, record| {
                    if let Some(c) = t.cells.get_mut(entry as usize) {
                        c.record = record;
                        c.known = false;
                    }
                });
                self.tally.tables += 1;
                return;
            }
            let (counts, mut lines) = layout.lines();
            let persistent = if r.prefetch_views { self.views_base.unwrap_or_else(|| get(r.engine.views)) } else { 0 };
            for (kind, count) in counts.into_iter().enumerate() {
                for line in lines.by_ref().take(count) {
                    let record = r.engine.record(self.ctx, pipe, kind, line);
                    // Transient draw-local records are decoded later one by one; prefetch them together while walking the layout.
                    #[cfg(target_arch = "x86_64")]
                    if r.prefetch_views && is_non_persistent_view_record(record, persistent) {
                        std::arch::x86_64::_mm_prefetch::<{ std::arch::x86_64::_MM_HINT_T0 }>(record as *const i8);
                    }
                    if let Some(c) = t.cells.get_mut(line.entry as usize) {
                        c.record = record;
                        c.known = false;
                    }
                }
            }
        }
        self.tally.tables += 1;
    }

    #[inline]
    fn first_view(&self) -> u64 {
        // SAFETY: a variable of the engine's.
        self.views_base.unwrap_or_else(|| unsafe { get(self.r.engine.views) })
    }

    /// The persistent place of a record of the engine's, if it has one.
    fn persistent(&self, record: u64) -> Option<u32> {
        let place = record.wrapping_sub(self.first_view()) / 32;
        (place < u64::from(TITLE)).then_some(place as u32)
    }

    /// The entry of a table, looked up.
    unsafe fn cell(&mut self, n: usize, i: usize, entry: u32) -> Cell {
        let t = &self.tables[n][i];
        if t.run != NONE {
            let Some(place) = t.place(entry) else { return EMPTY };
            let record = self.first_view() + 32 * u64::from(place);
            let slot = self.r.views.of(place);
            let (va, size) = self.r.views.bytes(slot);
            return Cell { record, slot, va, size, ..EMPTY };
        }
        // SAFETY: the caller's transient table.
        unsafe { self.transient_cell(n, i, entry) }
    }

    #[inline]
    unsafe fn transient_cell(&mut self, n: usize, i: usize, entry: u32) -> Cell {
        let Some(&c) = self.tables[n][i].cells.get(entry as usize) else { return EMPTY };
        if c.known {
            return c;
        }
        // SAFETY: the caller's: a record the engine wrote.
        let c = unsafe { self.look_up(c.record) };
        self.tables[n][i].cells[entry as usize] = c;
        c
    }

    #[inline]
    unsafe fn look_up(&mut self, record: u64) -> Cell {
        if record == 0 {
            return EMPTY;
        }
        let r = self.shared();
        if let Some(place) = self.persistent(record) {
            let slot = r.views.of(place);
            let (va, size) = r.views.bytes(slot);
            return Cell { record, slot, va, size, ..EMPTY };
        }
        // SAFETY: the caller's record, outside the persistent heap.
        unsafe { self.look_up_bytes(record) }
    }

    unsafe fn look_up_bytes(&mut self, record: u64) -> Cell {
        let r = self.shared();
        // Darner d0f9160 (GPL-3.0-or-later). Use one snapshot of the 32-byte record for
        // both decisions. Native's raw decoder also handles translated buffer addresses.
        // SAFETY: the caller's record, as for constants_at and raw_bytes.
        let snapshot = r.single_decode.then(|| unsafe { get::<Words>(record as usize) });
        let constants = match &snapshot {
            Some(words) => records::constants_of(words),
            None => unsafe { Views::constants_at(record) },
        };
        let bytes = match (constants, &snapshot) {
            (Some((address, size)), _) => Some((address, u64::from(size))),
            (None, Some(words)) => r.views.raw_bytes_of(words),
            (None, None) => unsafe { r.views.raw_bytes(record) },
        };
        match bytes {
            Some((address, len)) => {
                let address = r.space.title_address(address);
                self.count_spilled(address, len);
                let size = if constants.is_some() { len as u32 } else { 0 };
                let bytes = if constants.is_some() { 0 } else { len.min(u32::MAX.into()) as u32 };
                super::lives::gives(if constants.is_some() { super::lives::For::Constants } else { super::lives::For::Reads }, address, len);
                if r.fast_lookup && address % 16 == 0 && let Some((va, short)) = r.space.backed_view(address, len) {
                    return Cell { record, slot: NONE, short: short_word(short), va, size, len: bytes, ..EMPTY };
                }
                self.reach("a view of bytes", address, len);
                let short = if address % 16 == 0 { r.space.short(address, len).map_or(0, short_word) } else { 0 };
                if short == 0 && constants.is_some() {
                    // SAFETY: bytes the card would read.
                    if let Some((va, short)) = unsafe { self.copy_constants(address, len as u32) } {
                        return Cell { record, slot: NONE, short: short_word(short), va, cbv_va: va, size, ..EMPTY };
                    }
                    r.why_of("constants of a draw the programs cannot name", || format!("{len} bytes at {address:#x}"));
                }
                Cell { record, slot: NONE, short, va: r.space.va(address), size, len: bytes, ..EMPTY }
            }
            None => Cell { record, slot: NONE, ..EMPTY },
        }
    }

    /// The view in the slot is about to be read, by work that may be done only once: a texture that is on its way is waited for ([`Views::bring`]).
    /// (Entries a program names itself, nearly all of them the engine's own. What it looks up by numbers of its material comes when it comes.)
    #[inline]
    fn bring(&self, slot: u32) {
        if self.r.views.is_coming(slot) {
            self.r.views.bring(slot);
        }
    }

    /// The slot with the view of an entry, made now if it is a draw's own.
    unsafe fn slot_of(&mut self, n: usize, i: usize, entry: u32) -> u32 {
        let t = &self.tables[n][i];
        if self.r.views.optimize() && t.run != NONE {
            return t.place(entry).map_or(NULL, |place| self.r.views.of(place));
        }
        // SAFETY: the caller's. Inline the transient lookup after testing run.
        let c = unsafe {
            if self.recorder_opt && t.run == NONE { self.transient_cell(n, i, entry) } else { self.cell(n, i, entry) }
        };
        if c.slot != NONE {
            return c.slot;
        }
        // SAFETY: the caller's resolved cell has no slot yet.
        unsafe { self.make_slot(n, i, entry, c) }
    }

    unsafe fn make_slot(&mut self, n: usize, i: usize, entry: u32, c: Cell) -> u32 {
        // SAFETY: the engine's record of this draw.
        let slot = unsafe {
            match if c.record != 0 && c.va != 0 { Views::constants_at(c.record) } else { None } {
                Some((_, size)) => {
                    let slot = self.ring_slots(1);
                    let va = if c.va % 256 == 0 { c.va } else { self.beside(n, i, entry).map_or(0, |(va, _)| va) };
                    self.r.views.copied(slot, va, size);
                    slot
                }
                None if self.r.views.optimize() => self.r.views.draw_slot(&mut self.ring, c.record),
                None => {
                    let slot = self.ring_slots(1);
                    self.r.views.transient(slot, c.record);
                    slot
                }
            }
        };
        if let Some(cell) = self.tables[n][i].cells.get_mut(entry as usize) {
            cell.slot = slot;
            if cell.va == 0 {
                cell.va = self.r.views.va(slot);
            }
        }
        slot
    }

    /// Called after slot_of: resolving a slot already looked up the cell. A
    /// ready record needs only the place, even if its view borrows another slot.
    #[inline]
    fn slot_record(&self, n: usize, i: usize, entry: u32) -> u64 {
        let t = &self.tables[n][i];
        if t.run == NONE {
            t.cells.get(entry as usize).map_or(0, |c| c.record)
        } else {
            t.place(entry).map_or(0, |place| self.first_view() + 32 * u64::from(place))
        }
    }

    /// The program reads an entry's bytes, which lie at `va` on the card.
    unsafe fn reads_bytes(&mut self, n: usize, i: usize, entry: u32, va: u64) {
        // SAFETY: the caller's.
        let c = unsafe { self.cell(n, i, entry) };
        let views = &self.shared().views;
        let len = if c.slot != NONE { views.bytes_in(c.slot).1 } else { c.len.into() };
        if let Some(touch) = self.argument_touch() {
            touch.bytes(va, len, false);
        }
    }

    /// The card's address of an entry's bytes (0: it has none).
    unsafe fn bytes_of(&mut self, n: usize, i: usize, entry: u32) -> u64 {
        // SAFETY: the caller's.
        unsafe { self.constants_of(n, i, entry).0 }
    }

    /// The same, and how many there are, if they are constants (else 0).
    unsafe fn constants_of(&mut self, n: usize, i: usize, entry: u32) -> (u64, u32) {
        // SAFETY: the caller's.
        unsafe {
            let c = if self.v2 {
                let t = &self.tables[n][i];
                // Read a ready table's live descriptor without constructing
                // a Cell or computing a record address just for its VA.
                if t.run != NONE {
                    let views = &self.r.views;
                    return t.place(entry).map_or((0, 0), |place| views.bytes(views.of(place)));
                }
                self.transient_cell(n, i, entry)
            } else {
                self.cell(n, i, entry)
            };
            if c.va == 0 && c.slot == NONE {
                let slot = self.slot_of(n, i, entry);
                return self.r.views.bytes(slot);
            }
            (c.va, c.size)
        }
    }

    /// Resolve the aligned address separately from the raw view. A longer read may
    /// need a zero-padded copy even when the original address is already aligned.
    /// The second result permits reuse. Retry any failed padding on the next draw.
    #[inline]
    unsafe fn cbv_va(&mut self, n: usize, i: usize, entry: u32, end: u32) -> (u64, bool) {
        let cache = self.r.source_cache && self.tables[n][i].run == NONE;
        if cache && let Some(c) = self.tables[n][i].cells.get(entry as usize)
            && c.known && c.cbv_va != 0 && (c.size == 0 || end <= c.size)
        {
            return (c.cbv_va, true);
        }
        // SAFETY: the caller's table and record.
        unsafe {
            let (va, size) = self.constants_of(n, i, entry);
            let needs_padding = size != 0 && end > size;
            if needs_padding && let padded @ 1.. = self.longer(n, i, entry, end) {
                return (padded, true);
            }
            let aligned = if va % 256 == 0 { va } else { self.beside(n, i, entry).map_or(0, |(va, _)| va) };
            let reusable = aligned != 0 && !needs_padding;
            if cache && reusable && let Some(cell) = self.tables[n][i].cells.get_mut(entry as usize) {
                cell.cbv_va = aligned;
            }
            (aligned, reusable)
        }
    }

    /// The card's address of a copy of an entry's constants that begins on 256 bytes, made once a list, and their size. (Blocks of constants in
    /// the game's files begin on 16 bytes, which a card of a PC does not take as constants.) `None`: they are no constants, or have no memory.
    unsafe fn beside(&mut self, n: usize, i: usize, entry: u32) -> Option<(u64, u32)> {
        // SAFETY: the caller's: a record the engine wrote, and bytes the card would read.
        unsafe {
            let t = &self.tables[n][i];
            let record = if !self.r.fast_lookup {
                self.cell(n, i, entry).record
            } else if t.run != NONE {
                self.first_view() + 32 * u64::from(t.place(entry)?)
            } else {
                t.cells.get(entry as usize)?.record
            };
            if record == 0 {
                return None;
            }
            let (address, size) = Views::constants_at(record)?;
            let (va, _) = self.copy_constants(self.r.space.title_address(address), size)?;
            Some((va, size.min(65536)))
        }
    }

    /// The card's address of a copy of an entry's constants with noughts behind them up to byte `end`, made once a list, for a program that reads so
    /// far: the console gives noughts there, and a root view of a PC's card whatever lies there. 0: only the card has them. (From Tequila's
    /// `crates/larp-gpu/src/draw.rs`, GPL-3.0-or-later.) `LARP_CBV_PAD=0`: they are read as they lie.
    #[cold]
    unsafe fn longer(&mut self, n: usize, i: usize, entry: u32, end: u32) -> u64 {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ON.get_or_init(|| !std::env::var("LARP_CBV_PAD").is_ok_and(|v| matches!(v.trim(), "0" | "off"))) {
            return 0;
        }
        // SAFETY: the caller's: a record the engine wrote, and bytes the card would read.
        unsafe {
            let record = self.cell(n, i, entry).record;
            let Some((address, size)) = (record != 0).then(|| Views::constants_at(record)).flatten() else { return 0 };
            let (address, all) = (self.r.space.title_address(address), padded(size, end));
            if all == 0 {
                return 0;
            }
            if let Some(&va) = self.longer.get(&(address, size, all)) {
                return va;
            }
            let (at, to) = self.room(u64::from(all), 256);
            let to = to.cast::<u8>();
            if !self.r.space.read(address, to, u64::from(size)) {
                return 0;
            }
            to.add(size as usize).write_bytes(0, (all - size) as usize);
            self.tally.beside += 1;
            self.tally.beside_bytes += u64::from(all);
            // Keep the warning and first six examples. Subsequent successful
            // extensions need only a counter, folded into the report in line().
            if !self.recorder_opt || self.r.padded_constants.fetch_add(1, Relaxed) < EXAMPLES {
                self.r.why_of(PADDED_CONSTANTS, || format!("{size} bytes at {address:#x}, read up to {end}"));
            }
            let va = self.r.views.tables.va + at;
            self.longer.insert((address, size, all), va);
            va
        }
    }

    /// A copy of constants of the title's on a multiple of 256 bytes: its address on the card, and the short one. It serves until their memory
    /// is written again ([`Kept`]); where nobody sees that it is one of this list's, in the tables' buffer. `None`: they have no memory.
    unsafe fn copy_constants(&mut self, address: u64, size: u32) -> Option<(u64, u64)> {
        let size = size.min(65536);
        if let Some(&found) = self.beside.get(&(address, size)) {
            return Some(found);
        }
        // SAFETY: the caller's: bytes the card would read.
        if let Some(found) = unsafe { self.r.kept.get(address, size) } {
            self.beside.insert((address, size), found);
            return Some(found);
        }
        let (at, to) = self.room(u64::from(size), 256);
        // SAFETY: the caller's: bytes the card would read; the room is this long.
        if !unsafe { self.r.space.read(address, to.cast(), u64::from(size)) } {
            return None;
        }
        self.tally.beside += 1;
        self.tally.beside_bytes += u64::from(size);
        let t = &self.r.views.tables;
        let found = (t.va + at, t.short + at);
        self.beside.insert((address, size), found);
        Some(found)
    }

    /// `count` slots of the ring in a row.
    fn ring_slots(&mut self, count: u32) -> u32 {
        self.ring.take(&self.r.views, count)
    }

    /// Room in the tables' buffer: its place there and where to write.
    fn room(&mut self, bytes: u64, align: u64) -> (u64, *mut u32) {
        Self::room_in(&self.r, &mut self.piece, bytes, align)
    }

    // Structure preparation borrows its build scratch throughout the geometry loop.
    fn room_in(r: &Renderer, piece: &mut (u64, u64), bytes: u64, align: u64) -> (u64, *mut u32) {
        debug_assert!(bytes <= PIECE);
        let mut at = piece.1.next_multiple_of(align);
        if at + bytes > PIECE {
            piece.0 = WORDS + r.pieces.take() * PIECE;
            at = 0;
        }
        piece.1 = at + bytes;
        let place = piece.0 + at;
        (place, (r.views.tables.cpu + place as usize) as *mut u32)
    }

    /// A program is given the whole table. The views it takes by their numbers are among `numbers`; of all others it can only read bytes.
    /// `copies`: the entries whose numbers are those of copies.
    unsafe fn looks_up(&mut self, n: usize, i: usize, whose: usize, program: u64, numbers: [&[(u8, u32)]; 2], copies: &[(u32, u32)]) {
        let table = &mut self.tables[n][i];
        let (stamp, run, count) = (table.stamp, table.run, table.cells.len() as u32);
        // The caller has a Touch. A transient stamp belongs to just this table
        // until its next rebuild (including on list open). Keep its first plan
        // here instead of growing a hash set by one entry per draw. Ready stamps
        // can recur across bindings, and additional plans still need the set.
        if self.v2 && run == NONE && stamp != 0 && (table.watched == 0 || table.watched == whose) {
            if table.watched == whose {
                return;
            }
            table.watched = whose;
        } else {
            let Some(touch) = self.argument_touch() else { return };
            if !touch.stamps.insert((stamp, whose)) {
                return;
            }
        }
        let r = self.shared();
        let scan = self.record_opt;
        let mut next = 0;
        let mut notes = |touch: &mut Touch, entry: u32, slot: u32| {
            let [number, half] = numbers.map(|all| all.binary_search_by_key(&entry, |a| a.1).is_ok());
            let named = number || half;
            let by = if half { By::Half(program) } else { By::Word(program) };
            match r.views.texture_in(slot) {
                _ if copy_at(copies, &mut next, entry, scan).is_some() => {}
                0 => {
                    let (va, len, unordered) = r.views.bytes_in(slot);
                    touch.bytes(va, len, unordered && named);
                }
                texture if named => touch.reads(texture, by),
                _ => {}
            }
        };
        if run != NONE {
            // SAFETY: the caller's; a layout of the engine's.
            let said = u32::from(unsafe { get::<u16>(self.tables[n][i].layout + 8) });
            let Some(touch) = self.argument_touch() else { return };
            // (One the engine has made ready, with as many views as it likes.)
            touch.looks_up |= said == 0;
            for entry in (0..said).take_while(|entry| run + entry < TITLE) {
                notes(touch, entry, r.views.of(run + entry));
            }
            return;
        }
        for e in 0..count {
            // SAFETY: run == NONE above, so this is a transient table.
            let c = unsafe { if self.v2 { self.transient_cell(n, i, e) } else { self.cell(n, i, e) } };
            let slot = if c.slot != NONE || c.record == 0 || c.len != 0 || c.va != 0 { c.slot } else { unsafe { self.slot_of(n, i, e) } };
            let Some(touch) = self.argument_touch() else { return };
            if slot == NONE {
                touch.bytes(c.va, c.len.into(), false);
                continue;
            }
            notes(touch, e, slot);
        }
    }

    /// Resolving entries may itself allocate from room(). Reserve the upload
    /// only once all words have been resolved, in entry order.
    #[inline]
    unsafe fn upload_words(&mut self, n: usize, i: usize, packed: bool, whose: Option<usize>, words: &[u32]) -> u64 {
        let (at, to) = self.room(words.len().max(1) as u64 * 4, 16);
        // SAFETY: one table fits in a piece, and the words are in local scratch.
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), to, words.len()) };
        self.tally.table_words += words.len() as u64;
        if let Some(whose) = whose {
            self.tables[n][i].words.push((packed, whose, at));
        }
        at
    }

    /// The map composite gets its dimensions from entry 2 and its matrix from entry 6.
    /// Only its private table may see this copy. Never edit shared constants in place.
    unsafe fn map_projection(&mut self, i: usize) -> Option<u32> {
        let r = self.shared();
        // SAFETY: the caller is binding the verified composite's graphics table.
        let slot = unsafe { self.slot_of(0, i, 2) };
        let layout = r.textures.numbered(r.views.texture_in(slot))?.map_layout?;
        let record = self.slot_record(0, i, 6);
        if record == 0 {
            return None;
        }
        // SAFETY: a live entry in this table, as in look_up_bytes.
        let words = unsafe { get::<Words>(record as usize) };
        let (address, size) = records::constants_of(&words).map(|(a, n)| (a, u64::from(n))).or_else(|| r.views.raw_bytes_of(&words))?;
        if !(176..=PIECE).contains(&size) || size % 4 != 0 {
            return None;
        }
        let mut copy = vec![0u32; size as usize / 4];
        // SAFETY: the engine keeps this binding live during the draw. Space checks
        // the range before reading and the destination holds exactly size bytes.
        if !unsafe { r.space.read(r.space.title_address(address), copy.as_mut_ptr().cast(), size) } {
            return None;
        }
        layout.project(&mut copy);
        let (at, to) = self.room(size, 16);
        // SAFETY: list-local storage for this copy, distinct from the scratch vector.
        unsafe { std::ptr::copy_nonoverlapping(copy.as_ptr(), to, copy.len()) };
        Some(short_word(r.views.tables.short + at))
    }

    /// Where the words of table `i` lie in the tables' buffer, for a program that wants them so.
    ///
    /// Most programs take a word with a short address as well as a slot's number. `plan` names the entries it takes as a number only, and
    /// `halves` those it wants shown another way: a table with such an entry gets words of its own.
    unsafe fn words(&mut self, n: usize, i: usize, title_slot: u8, packed: bool, plan: &Plan, stage: &StagePlan) -> u64 {
        let run = self.tables[n][i].run;
        let projection = if n == 0 && title_slot == 0 && map_resolution::current().is_some()
            && matches!(stage.stage, super::desc::Stage::Pixel | super::desc::Stage::Quad)
            && self.hashes()[2] == Some(map_resolution::COMPOSITE)
        {
            // SAFETY: the caller's table, for this draw alone.
            unsafe { self.map_projection(i) }
        } else {
            None
        };
        // Watched lists still need looks_up to account for byte reads, even with no named views.
        if projection.is_none() && self.r.fast_lookup && run != NONE && plan.slot_entries.is_empty() && stage.halves.is_empty() && !self.has_touch() {
            return Views::table(run, packed);
        }
        let r = self.shared();
        let numbers = plan.slot_entries_of(title_slot);
        let halves = stage.halves_of(title_slot);
        if n == 1 {
            for &(_, e) in numbers {
                // SAFETY: the caller's.
                let slot = unsafe { self.slot_of(n, i, e) };
                self.bring(slot);
            }
        }
        tap::named(&r.views, run, numbers, halves);
        // Entries that show a copy, and in which slots.
        self.word_copies.clear();
        if let Some(program) = self.argument_touch().map(|t| t.program) {
            let mut copies = std::mem::take(&mut self.word_copies);
            if !self.known.1.is_empty() && overlap::live() {
                for &(_, e) in numbers.iter().filter(|&&(_, e)| e != u32::MAX && halves.binary_search(&(title_slot, e)).is_err()) {
                    // SAFETY: the caller's.
                    unsafe {
                        let slot = self.slot_of(n, i, e);
                        let (texture, record) = (r.views.texture_in(slot), self.slot_record(n, i, e));
                        if texture != 0
                            && let Some((to, instead)) = self.copy_for(program, texture, record)
                            && let Some(touch) = self.argument_touch()
                        {
                            touch.instead.push(instead);
                            copies.push((e, to));
                        }
                    }
                }
            }
            // SAFETY: the caller's.
            unsafe { self.looks_up(n, i, std::ptr::from_ref(plan) as usize, program, [numbers, halves], &copies) };
            self.word_copies = copies;
        }
        let reusable = projection.is_none() && self.word_copies.is_empty();
        let special = if run != NONE {
            !halves.is_empty() || numbers.iter().any(|&(_, e)| run + e < TITLE && r.views.is_short(r.views.of(run + e)))
        } else {
            !halves.is_empty() || !numbers.is_empty()
        };
        if run != NONE && !special && reusable {
            return Views::table(run, packed);
        }
        let whose = if special { std::ptr::from_ref(plan) as usize ^ halves.as_ptr() as usize } else { 0 };
        if reusable && let Some(&(.., at)) = self.tables[n][i].words.iter().find(|w| w.0 == packed && w.1 == whose) {
            return at;
        }
        // Small transient tables with no overrides can keep their words on
        // the stack and leave the copy/half/number searches out of this loop.
        if self.recorder_opt && self.record_opt && run == NONE && !special && reusable
            && self.tables[n][i].cells.len() <= 16
        {
            let mut words = [0; 16];
            let count = self.tables[n][i].cells.len();
            // SAFETY: the caller's transient cells and the upload reserved below.
            unsafe {
                for (e, word) in words[..count].iter_mut().enumerate() {
                    let c = self.transient_cell(n, i, e as u32);
                    *word = match c.short_for(n == 1) {
                        0 => {
                            let slot = if c.slot != NONE { c.slot } else { self.make_slot(n, i, e as u32, c) };
                            r.views.word(slot, packed)
                        }
                        short => short,
                    };
                }
                return self.upload_words(n, i, packed, Some(whose), &words[..count]);
            }
        }
        // SAFETY: the caller's.
        unsafe {
            let last = numbers.last().into_iter().chain(halves.last()).map(|e| e.1 + 1).max().unwrap_or(0);
            let count = if run != NONE {
                self.tally.ready_copied += 1;
                let said = u32::from(get::<u16>(self.tables[n][i].layout + 8));
                if said == 0 { UNSAID.max(last) } else { said.max(last) }
            } else {
                self.tables[n][i].cells.len() as u32
            };
            // Resolving an entry can itself allocate constants from room(). Stage the words
            // locally until all such allocations are done, then write the upload buffer once.
            let mut words = if r.word_scratch {
                self.word_scratch.reserve(count as usize);
                std::mem::take(&mut self.word_scratch)
            } else {
                Vec::with_capacity(count as usize)
            };
            let (mut numbers, mut halves) = (numbers, halves);
            // Ordinary entries of a ready table need just the current
            // lender's word. Avoid building a Cell and resolving it twice.
            let direct = run != NONE && r.views.optimize2();
            // A transient cell keeps its resolved slot until the table is rebuilt.
            // Ready tables can change in place, so keep every original lookup there.
            let transient = self.record_opt && run == NONE;
            let mut next = 0;
            for e in 0..count {
                let cell = if transient { Some(self.transient_cell(n, i, e)) } else if direct { None } else { Some(self.cell(n, i, e)) };
                let slot = |rec: &mut Self| match cell {
                    Some(c) if transient && c.slot != NONE => c.slot,
                    Some(c) if transient => rec.make_slot(n, i, e, c),
                    _ => rec.slot_of(n, i, e),
                };
                let word = if e == 6 && let Some(word) = projection {
                    word
                } else if let Some(to) = copy_at(&self.word_copies, &mut next, e, self.record_opt) {
                    r.views.slot_word(to, packed)
                } else if names_entry(&mut halves, (title_slot, e), r.word_scan) {
                    let record = cell.map_or_else(|| self.slot_record(n, i, e), |c| c.record);
                    let twin = self.ring_slots(1);
                    if record != 0 && r.views.twin(twin, record) { r.views.slot_word(twin, packed) } else { r.views.slot_word(slot(self), packed) }
                } else if names_entry(&mut numbers, (title_slot, e), r.word_scan) {
                    let c = cell.unwrap_or_else(|| self.cell(n, i, e));
                    let copy = if c.va % 256 != 0 { self.beside(n, i, e) } else { None };
                    if let Some((va, size)) = copy {
                        let slot = self.ring_slots(1);
                        r.views.copied(slot, va, size);
                        slot
                    } else {
                        r.views.slot_word(slot(self), packed)
                    }
                } else if let Some(short @ 1..) = cell.map(|c| c.short_for(n == 1)) {
                    short
                } else {
                    r.views.word(slot(self), packed)
                };
                words.push(word);
            }
            let at = self.upload_words(n, i, packed, reusable.then_some(whose), &words);
            if r.word_scratch {
                words.clear();
                self.word_scratch = words;
            }
            at
        }
    }

    /// Sets what one program of a pipeline wants.
    #[expect(clippy::too_many_arguments, reason = "all of it is the draw's")]
    unsafe fn stage(&mut self, list: Commands<'_>, pipe: Pipe, n: usize, slots: &SlotTable<'_>, plan: &Plan, stage: &StagePlan, quad: u32) {
        let r = self.shared();
        let nothing = r.nothing.va;
        let (_, constants, shader, unordered) = pipe.values();
        let has_touch = self.has_touch();
        // SAFETY: the caller's, all the way down.
        unsafe {
            let mut shifts = 0u32;
            for v in &stage.raw_srvs {
                let Some(i) = slots.table_at(v.slot) else {
                    self.set(list, n, v.param, Kind::Shader, nothing);
                    continue;
                };
                // The overlap tracker must still see the read on every watched list.
                let stamp = self.tables[n][i].source(r.source_cache && !has_touch);
                if let Some(shift) = self.sets[n].source(v.param, stamp, v.entry, 0) {
                    shifts |= u32::from(shift) << (2 * v.shift_index);
                    continue;
                }
                let va = self.bytes_of(n, i, v.entry);
                if va != 0 && has_touch {
                    self.reads_bytes(n, i, v.entry, va);
                }
                let shift = (va % 16 / 4) as u8;
                shifts |= u32::from(shift) << (2 * v.shift_index);
                self.set(list, n, v.param, Kind::Shader, if va == 0 { nothing } else { va & !15 });
                if va != 0 {
                    self.sets[n].remember(v.param, stamp, v.entry, 0, shift);
                }
            }
            for v in &stage.structures {
                let at = slots.table_at(v.slot).map_or(0, |i| self.structure_of(n, i, v.entry));
                self.set(list, n, v.param, Kind::Shader, at);
                if let Some(param) = v.places {
                    let places = r.rays.beside(at).map_or(nothing, |place| r.rays.pool() + place);
                    self.set(list, n, param, Kind::Unordered, places);
                }
            }
            if let Some(param) = stage.pool {
                self.set(list, n, param, Kind::Unordered, r.rays.pool());
            }
            for v in &stage.cbvs {
                let table = slots.table_at(v.slot);
                let stamp = table.map_or(0, |i| self.tables[n][i].source(r.source_cache));
                if self.sets[n].source(v.param, stamp, v.entry, v.end).is_some() {
                    continue;
                }
                let (va, reusable) = table.map_or((0, false), |i| self.cbv_va(n, i, v.entry, v.end));
                if va == 0 {
                    let c = table.map(|i| self.cell(n, i, v.entry)).filter(|c| c.record != 0);
                    let says = c.and_then(|c| Views::constants_at(c.record));
                    // (The engine has records that say there are none.)
                    if !matches!(says, Some((0, _) | (_, 0))) && !c.is_some_and(|c| r.engine.no_constants(c.record as usize)) {
                        r.why_of("a program's constants that are nowhere", || format!("entry {} of table {}: {:?} says {}", v.entry, v.slot, c.map(|c| (c.slot, c.short)), r.of_record(c.map_or(0, |c| c.record))));
                    }
                }
                self.set(list, n, v.param, Kind::Constants, if va == 0 { nothing } else { va });
                if reusable {
                    self.sets[n].remember(v.param, stamp, v.entry, v.end, 0);
                }
            }
            for (all, (first, count), values, kind) in
                [(&stage.root_srvs, slots.roots.shader, shader, Kind::Shader), (&stage.root_uavs, slots.roots.unordered, unordered, Kind::Unordered)]
            {
                for v in all {
                    let i = v.slot.wrapping_sub(first);
                    let mut va = 0;
                    if i < count {
                        let address = r.space.title_address(ctx!(self, values + 8 * usize::from(i)));
                        self.reach("a root address", address, 4);
                        // Do this even when set() reuses the previous binding.
                        if matches!(kind, Kind::Unordered) {
                            r.buffers.root_uav(address);
                        }
                        va = r.space.va(address);
                        if let Some(touch) = self.argument_touch() {
                            touch.bytes(va, overlap::UNSAID, matches!(kind, Kind::Unordered));
                        }
                    }
                    self.set(list, n, v.param, kind, if va == 0 { nothing } else { va });
                }
            }
            if !stage.root_cbvs.is_empty() {
                r.why("a root constant view of the title's");
                stage.root_cbvs.iter().for_each(|v| self.set(list, n, v.param, Kind::Constants, nothing));
            }
            for (run, unordered) in stage.srvs.iter().map(|r| (r, false)).chain(stage.uavs.iter().map(|r| (r, true))) {
                // Watched lists, half-format views and missing entries retain the full path.
                if r.fast_lookup && !has_touch && self.seen.is_none() && let (1, [(0, v)]) = (run.count, &run.views[..])
                    && stage.halves.binary_search(&(v.slot, v.entry)).is_err()
                    && !wants_raw(v, unordered)
                    && let Some(i) = slots.table_at(v.slot)
                    && let Some((handle, shift)) = self.single_view(n, i, v.entry, v.shift_index < 16, unordered)
                {
                    if v.shift_index < 16 {
                        shifts |= shift << (2 * v.shift_index);
                    }
                    self.set(list, n, run.param, Kind::Views, handle);
                    continue;
                }
                let (slot, of_run) = self.run(n, slots, run, &stage.halves, unordered);
                shifts |= of_run;
                self.set(list, n, run.param, Kind::Views, r.views.card(slot).ptr);
            }
            for s in &stage.samplers {
                // (All of them name the engine's sampler heap itself, by number.)
                if s.slot != 0xff {
                    r.why("samplers out of a table");
                }
                self.set(list, n, s.param, Kind::Views, r.views.sampler_card(s.first).ptr);
            }
            let Some(w) = &stage.words else { return };
            let count = (w.count as usize).min(64);
            let (mut small, mut full);
            let words = if r.fast_lookup && count <= 16 {
                small = [0u32; 16];
                &mut small[..count]
            } else {
                full = [0u32; 64];
                &mut full[..count]
            };
            for &(i, from) in &w.from {
                let word = match from {
                    // (Of the last dispatch: no draw is told that.)
                    Source::Constant { dword: 0, .. } if let Some(word) = self.first_word.filter(|_| pipe != Pipe::Graphics) => word,
                    Source::Constant { dword, .. } => ctx!(self, constants + 4 * dword as usize),
                    Source::Table { slot, packed } => match slots.table_at(slot) {
                        Some(i) => (self.words(n, i, slot, packed, plan, stage) * 8) as u32,
                        None => {
                            r.why("a program wants a table the engine's layout does not have");
                            0
                        }
                    },
                    Source::Zero => 0,
                    Source::FirstGroupX => self.first_group,
                    Source::Lamps(word) if pipe != Pipe::Graphics => self.lamp_word(list, pipe, word),
                    Source::Lamps(_) => 0,
                    Source::Address { slot, entry, high } => {
                        let at = slots.table_at(slot).and_then(|i| self.structure_named(n, i, entry)).unwrap_or(0);
                        if high { (at >> 32) as u32 } else { at as u32 }
                    }
                    Source::QuadMask => quad,
                    Source::RawShifts => shifts,
                    Source::Other(what) => {
                        r.why(&format!("a program wants a word of kind {what:#x}"));
                        0
                    }
                };
                if let Some(to) = words.get_mut(i as usize) {
                    *to = word;
                }
            }
            match w.at {
                WordsAt::Constants { param } => {
                    if self.dedup && matches!(self.sets[n].block(param, words), Some((_, true))) {
                        return;
                    }
                    let Some(list) = commands(&self.open, list) else { return };
                    if n == 0 {
                        state_call!(list, SetGraphicsRoot32BitConstants(param, words.len() as u32, words.as_ptr().cast(), 0));
                    } else {
                        state_call!(list, SetComputeRoot32BitConstants(param, words.len() as u32, words.as_ptr().cast(), 0));
                    }
                }
                WordsAt::View { param } => {
                    let block = if r.views.optimize() { self.sets[n].block(param, words) } else { None };
                    if let Some((index, true)) = block && self.sets[n].uploaded[index] != 0 {
                        // Another plan with this signature could have rebound this
                        // parameter. Check the actual binding even on an upload hit.
                        self.set(list, n, param, Kind::Constants, self.sets[n].uploaded[index]);
                        return;
                    }
                    let (at, to) = self.room(256, 256);
                    std::ptr::copy_nonoverlapping(words.as_ptr(), to, words.len());
                    let va = r.views.tables.va + at;
                    if let Some((index, _)) = block {
                        self.sets[n].uploaded[index] = va;
                    }
                    self.set(list, n, param, Kind::Constants, va);
                }
            }
        }
    }

    /// An unwatched singleton still needs the upload wait and raw shift.
    /// Resolve it once without repeating the slot and format checks in run_of.
    #[inline]
    unsafe fn single_view(&mut self, n: usize, i: usize, entry: u32, shift: bool, unordered: bool) -> Option<(u64, u32)> {
        let t = &self.tables[n][i];
        if t.run != NONE {
            let place = t.place(entry)?;
            self.r.views.tells_at(place, unordered);
            return Some(self.r.views.ready_view(place, shift));
        }
        if !self.v2 {
            return None;
        }
        // SAFETY: the caller's transient table. As in slot_of, only create a
        // descriptor if lookup did not already find one.
        let slot = unsafe {
            let c = self.transient_cell(n, i, entry);
            if c.slot == NONE { self.make_slot(n, i, entry, c) } else { c.slot }
        };
        self.bring(slot);
        let views = &self.r.views;
        views.tells(slot, unordered);
        Some((views.card(slot).ptr, if shift { views.shift(slot) } else { 0 }))
    }

    /// The first of the slots with a run of views: the view's own where it is one, else copies in the ring. And the bits of
    /// [`Source::RawShifts`] that belong to the raw views among them: their descriptors begin on 16 bytes, the program adds the rest.
    unsafe fn run(&mut self, n: usize, slots: &SlotTable<'_>, run: &Run, halves: &[(u8, u32)], unordered: bool) -> (u32, u32) {
        debug_assert!(self.run_copies.is_empty());
        // SAFETY: the caller's.
        let (first, shifts) = unsafe { self.run_of(n, slots, run, halves, unordered) };
        if !self.run_copies.is_empty() {
            self.finish_run_copies(first);
        }
        if unordered {
            let r = self.shared();
            if let Some(later) = self.argument_touch().filter(|t| t.program == overlap::MEASURES).and_then(|t| t.later.as_mut()) {
                later.at = r.views.place(first + later.place);
            }
        }
        (first, shifts)
    }

    /// Attach replacements to the list that recorded this run. Never carry them into another run.
    fn finish_run_copies(&mut self, first: u32) {
        if let Some(touch) = self.open.as_mut().and_then(|o| o.touch.as_deref_mut()) {
            touch.instead.extend(self.run_copies.drain(..).map(|(place, mut g)| {
                g.at = self.r.views.place(first + place);
                g
            }));
        } else {
            tracing::warn!("PC renderer: descriptor run lost its overlap tracking");
            self.run_copies.clear();
        }
    }

    /// A slot of the ring with the raw twin of an entry's view ([`Views::raw_twin`]), else `slot`.
    unsafe fn raw_slot(&mut self, n: usize, i: usize, entry: u32, slot: u32) -> u32 {
        let record = self.slot_record(n, i, entry);
        if record == 0 {
            return slot;
        }
        // The ring takes nothing back: where there is no twin, this slot stays unused until the ring starts over.
        let to = self.ring_slots(1);
        // SAFETY: the caller's: a record the engine wrote.
        if unsafe { self.r.views.raw_twin(to, record) } { to } else { slot }
    }

    unsafe fn run_of(&mut self, n: usize, slots: &SlotTable<'_>, run: &Run, halves: &[(u8, u32)], unordered: bool) -> (u32, u32) {
        let r = self.shared();
        let program = self.argument_touch().map(|t| t.program);
        let shift = |v: &super::plan::TableView, slot: u32| if v.shift_index < 16 { r.views.shift(slot) << (2 * v.shift_index) } else { 0 };
        // SAFETY: the caller's.
        unsafe {
            if let (1, [(0, v)]) = (run.count, &run.views[..])
                && halves.binary_search(&(v.slot, v.entry)).is_err()
            {
                return match slots.table_at(v.slot) {
                    Some(i) => {
                        let mut slot = self.slot_of(n, i, v.entry);
                        r.views.tells(slot, unordered);
                        self.bring(slot);
                        if !unordered && let Some(seen) = self.seen_instead(self.seen, slot) {
                            slot = seen;
                        } else if program.is_some() {
                            let record = self.slot_record(n, i, v.entry);
                            slot = self.sees(slot, record, unordered, 0);
                        }
                        // Behind `sees`, which may have put a view of its own of the same record in the slot's place.
                        if wants_raw(v, unordered) {
                            slot = self.raw_slot(n, i, v.entry, slot);
                        }
                        (slot, shift(v, slot))
                    }
                    None => (NULL, 0),
                };
            }
            let live_copies = program.is_some() && !unordered && !self.known.1.is_empty() && overlap::live();
            // Patchable overlap copies must retain their original allocation and miss boundaries.
            let ready_only = r.ready_runs && !live_copies && program != Some(overlap::MEASURES);
            let key = (self.seen.is_none() && (!ready_only || all_ready(run, slots.roots, &self.tables[n])))
                .then(|| RunKey::new(run, slots.roots, &self.tables[n], r.run_mask, program, live_copies));
            if let Some(known) = key.as_ref().and_then(|k| self.runs.get(k)).copied() {
                self.tally.runs_kept += 1;
                return known;
            }
            // Registers are u8, so even the widest run fits in one block.
            // Keep the short path small, including holes which must stay null.
            let (mut short, mut few, mut whole);
            let len = run.count as usize;
            let from: &mut [u32] = if r.views.optimize() && len <= INLINE_RUN {
                short = [NULL; INLINE_RUN];
                &mut short[..len]
            } else if len <= 64 {
                few = [NULL; 64];
                &mut few[..len]
            } else {
                whole = [NULL; super::views::BLOCK as usize];
                &mut whole[..len]
            };
            let mut shifts = 0;
            for (place, v) in &run.views {
                let Some(i) = slots.table_at(v.slot) else { continue };
                let mut slot = self.slot_of(n, i, v.entry);
                self.bring(slot);
                r.views.tells(slot, unordered);
                if halves.binary_search(&(v.slot, v.entry)).is_ok() {
                    let (twin, record) = (self.ring_slots(1), self.slot_record(n, i, v.entry));
                    if record != 0 && r.views.twin(twin, record) {
                        slot = twin;
                    }
                }
                if !unordered && let Some(seen) = self.seen_instead(self.seen, slot) {
                    slot = seen;
                } else if program.is_some() {
                    let record = self.slot_record(n, i, v.entry);
                    slot = self.sees(slot, record, unordered, *place);
                }
                if wants_raw(v, unordered) {
                    slot = self.raw_slot(n, i, v.entry, slot);
                }
                if let Some(f) = from.get_mut(*place as usize) {
                    *f = slot;
                }
                shifts |= shift(v, slot);
            }
            if from.windows(2).all(|w| w[1] == w[0] + 1) {
                self.tally.runs_in_place += 1;
                if !ready_only && let Some(key) = key {
                    self.runs.insert(key, (from[0], shifts));
                }
                return (from[0], shifts);
            }
            let short = if r.inline_runs { inline_run(from) } else { None };
            // Keep the vacancy across the copy so a new short run needs only
            // one hash and probe. Long runs still allocate a key only on miss.
            let mut vacant = None;
            let copied = match short {
                Some(slots) if r.views.optimize() => match self.short_copies.entry(slots) {
                    std::collections::hash_map::Entry::Occupied(e) => Some(*e.get()),
                    std::collections::hash_map::Entry::Vacant(e) => {
                        vacant = Some(e);
                        None
                    }
                },
                Some(slots) => self.short_copies.get(&slots).copied(),
                None => self.copies.get(&*from).copied(),
            };
            if let Some(first) = copied {
                self.tally.runs_again += 1;
                if let Some(key) = key {
                    self.runs.insert(key, (first, shifts));
                }
                return (first, shifts);
            }
            let first = self.ring.take(&r.views, run.count);
            if r.batch_copy {
                r.views.copy_many(first, from);
            } else {
                let mut to = first;
                for (slot, count) in copy_spans(from) {
                    r.views.copy(to, slot, count);
                    to += count;
                }
            }
            self.tally.runs += 1;
            if let Some(e) = vacant {
                e.insert(first);
            } else if let Some(key) = short {
                self.short_copies.insert(key, first);
            } else {
                let mut key = self.spare_keys.pop().unwrap_or_default();
                key.clear();
                key.extend_from_slice(from);
                self.copies.insert(key, first);
            }
            if let Some(key) = key {
                self.runs.insert(key, (first, shifts));
            }
            (first, shifts)
        }
    }
}

/// Waits while `pending`: yields first, as most waits are short, then sleeps between looks.
fn wait_while(mut pending: impl FnMut() -> bool) {
    for _ in 0..PIPELINE_YIELDS {
        if !pending() {
            return;
        }
        std::thread::yield_now();
    }
    let began = Instant::now();
    let mut said = false;
    while pending() {
        std::thread::sleep(PIPELINE_NAP);
        if !said && began.elapsed() > PIPELINE_SLOW {
            said = true;
            say_slow_wait();
        }
    }
}

#[cold]
fn say_slow_wait() {
    static FIRST: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = FIRST.get_or_init(Instant::now).elapsed();
    if due(&NEXT, now) {
        tracing::warn!("PC renderer: waiting over {} ms for the engine to make a pipeline object", PIPELINE_SLOW.as_millis());
    }
}

/// Whether it may be said at `now`; if so, not again for [`PIPELINE_SAID_EVERY`]. `next`: the millisecond from which it may.
fn due(next: &AtomicU64, now: Duration) -> bool {
    let now = now.as_millis() as u64;
    let from = next.load(Relaxed);
    now >= from && next.compare_exchange(from, now + PIPELINE_SAID_EVERY.as_millis() as u64, Relaxed, Relaxed).is_ok()
}

/// slow::begins is an inline flag check. Keep timing and diagnostic formatting
/// out of both hot loops when the driver isn't being timed.
#[cold]
fn timed_call(began: Instant, says: impl FnOnce() -> String) {
    slow::is_over(Some(began), says);
}

/// Counts why and gives nothing.
#[cold]
fn why<T>(r: &Renderer, why: &str) -> Option<T> {
    r.why(why);
    None
}

/// A list of rectangles as the pipeline draws them.
fn rectangles(how: Rectangles, work: Work) -> Option<Work> {
    match (how, work) {
        (Rectangles::GeometryStage, w) => Some(w),
        (Rectangles::Itself, Work::Vertices { count, instances, first }) => Some(Work::Vertices { count: 2 * count, instances, first: 2 * first }),
        _ => None,
    }
}

#[cfg(test)]
#[path = "recorder_tests.rs"]
mod tests;
#[cfg(test)]
pub(super) use tests::assert_warns;

#[test]
fn clean_graphics_arguments_require_the_same_live_inputs() {
    let (ready, constants, ..) = Pipe::Graphics.values();
    let mut memory = vec![0u64; (constants.max(ready) + 64) / 8];
    let plan = Plan { system: None, reno4: None, stages: vec![], slot_entries: vec![], slot_index: Default::default(), dwords: 0 };
    let mut roots = Roots::default();
    roots.tables[1] = (1, 3);
    let mut tables: [Table; 4] = Default::default();
    tables[1].stamp = 9;
    let mut clean = BoundClean {
        plan: std::ptr::from_ref(&plan) as usize, roots, quad: 15, transfers: 7, stamps: [0, 9, 0, 0], len: 1, ..Default::default()
    };
    clean.constants[0] = (2, 0);
    let hit = |t: &[Table; 4], m: &[u64]| clean.matches(m.as_ptr() as usize, t, 7, &plan, &roots, 15);
    assert!(hit(&tables, &memory));
    tables[1].dirty = true;
    assert!(!hit(&tables, &memory));
    tables[1].dirty = false;
    tables[1].stamp += 1;
    assert!(!hit(&tables, &memory));
    tables[1].stamp = 9;
    memory[ready / 8 + 1] = 42;
    assert!(!hit(&tables, &memory));
    memory[ready / 8 + 1] = 0;
    memory[constants / 8 + 1] = 12;
    assert!(!hit(&tables, &memory));
    memory[constants / 8 + 1] = 0;
    assert!(hit(&tables, &memory));
    let ctx = memory.as_ptr() as usize;
    assert!(!clean.matches(ctx, &tables, 8, &plan, &roots, 15));
    assert!(!clean.matches(ctx, &tables, 7, &plan.clone(), &roots, 15));
    assert!(!clean.matches(ctx, &tables, 7, &plan, &Roots::default(), 15));
    assert!(!clean.matches(ctx, &tables, 7, &plan, &roots, 3));
    let mut set = Set { bound_clean: Some(clean), ..Default::default() };
    set.anew(42);
    assert!(set.bound_clean.is_none());
}

#[test]
fn uploaded_words_require_the_same_parameter_length_content_and_signature() {
    let mut set = Set::default();
    assert_eq!(set.block(4, &[2, 3]), Some((0, false)));
    set.uploaded[0] = 256;
    assert_eq!(set.block(6, &[2, 3]), Some((1, false)));
    assert_eq!(set.block(4, &[2, 3]), Some((0, true)));
    assert_eq!(set.uploaded[0], 256);
    assert_eq!(set.block(4, &[2]), Some((0, false)));
    assert_eq!(set.uploaded[0], 0);
    assert_eq!(set.block(4, &[3]), Some((0, false)));
    assert_eq!(set.block(5, &[3]), None);
    set.anew(10);
    assert_eq!(set.block(4, &[3]), Some((0, false)));
}

#[test]
fn table_scan_matches_search_with_duplicates_and_overridden_entries() {
    let entries = [(2, 0), (2, 0), (2, 3), (2, 5), (2, 5), (2, 80), (2, u32::MAX)];
    let mut cursor = &entries[..];
    for e in (0..100).filter(|&e| e != 3).chain([u32::MAX]) {
        assert_eq!(names_entry(&mut cursor, (2, e), true), names_entry(&mut &entries[..], (2, e), false));
    }
}

#[test]
fn short_run_keys_distinguish_order_length_and_null_descriptors() {
    let mut map = Map::default();
    for (i, slots) in [&[2, 3][..], &[3, 2], &[2, 3, NULL], &[2, 3, NULL, NULL]].into_iter().enumerate() {
        assert_eq!(map.insert(inline_run(slots).unwrap(), i), None);
        assert_eq!(map[&inline_run(slots).unwrap()], i);
    }
    for len in 5..=12 {
        let mut slots = [NULL; 12];
        slots[..2].copy_from_slice(&[2, 3]);
        let key = inline_run(&slots[..len]).unwrap();
        assert_eq!(map.insert(key, len), None);
        assert_eq!(map[&key], len);
        slots[len - 1] = 0;
        assert!(!map.contains_key(&inline_run(&slots[..len]).unwrap()));
    }
    assert_eq!(inline_run(&[NULL; 13]), None);
    assert_eq!(inline_run(&[0; 64]), None);
}

#[cfg(test)]
mod pipeline_wait_tests {
    use super::*;

    #[test]
    fn a_wait_looks_until_the_object_is_made() {
        for looks in [1, 2, PIPELINE_YIELDS, PIPELINE_YIELDS + 1, PIPELINE_YIELDS + 3] {
            let mut seen = 0;
            wait_while(|| {
                seen += 1;
                seen < looks
            });
            assert_eq!(seen, looks);
        }
    }

    #[test]
    fn a_wait_sleeps_after_its_yields() {
        let mut seen = 0;
        let began = Instant::now();
        wait_while(|| {
            seen += 1;
            seen <= PIPELINE_YIELDS + 5
        });
        assert!(began.elapsed() >= PIPELINE_NAP * 5);
    }

    #[test]
    fn slow_waits_are_not_said_again_at_once() {
        let next = AtomicU64::new(0);
        let every = PIPELINE_SAID_EVERY;
        assert!(due(&next, Duration::ZERO));
        assert!(!due(&next, Duration::from_millis(1)));
        assert!(!due(&next, every - Duration::from_millis(1)));
        assert!(due(&next, every));
        assert!(!due(&next, every));
    }
}

#[cfg(test)]
fn test_run(slots: &[u8]) -> Run {
    use super::plan::TableView;
    let views = slots.iter().enumerate().map(|(i, &slot)| (i as u32, TableView { slot, entry: i as u32, shape: 2, shift_index: 0xff }));
    Run::new(0, slots.len() as u32, views.collect())
}

#[test]
fn cached_slot_lookup_matches_the_layout_for_every_title_slot() {
    let mut roots = Roots { tables: [(0, 7), (1, 7), (2, 7), (3, 255)], ..Default::default() };
    for slot in [0, 7, 63, 64, 128, 255] {
        for pair in &mut roots.tables[..3] {
            pair.1 = slot;
        }
        for _ in 0..4 {
            for fast in [false, true] {
                let slots = SlotTable::new(&roots, fast);
                for s in 0..=255 {
                    assert_eq!(slots.table_at(s), roots.table_at(s));
                }
            }
            roots.tables.rotate_left(1);
        }
    }
}

#[test]
fn ready_views_stop_at_the_heap_boundary_and_only_used_tables_gate_runs() {
    let roots = Roots { tables: [(1, 1), (2, 64), (3, 255), (0, 1)], ..Default::default() };
    let mut tables = [TITLE - 2, NONE, 10, NONE].map(|run| Table { run, ..Default::default() });
    assert_eq!(tables[0].place(1), Some(TITLE - 1));
    assert_eq!(tables[0].place(2), None);
    assert_eq!(tables[0].place(u32::MAX), None);
    assert_eq!(tables[1].place(0), None);
    assert_eq!(tables[1].place(1), None);
    let run = test_run(&[1, 255]);
    assert!(all_ready(&run, &roots, &tables));
    assert!(!all_ready(&test_run(&[64, 255]), &roots, &tables));
    tables[2].run = NONE;
    assert!(!all_ready(&run, &roots, &tables));
}

#[test]
fn parameter_sources_preserve_shift_and_read_extent_until_rebound() {
    let mut set = Set::default();
    let mut table = Table { run: NONE, stamp: 0x200_0000_0123, ..Default::default() };
    let stamp = table.source(true);
    assert_ne!(stamp, 0);
    assert_eq!(table.source(false), 0);
    table.run = 34;
    assert_eq!(table.source(true), 0, "a ready descriptor can change in place");
    for p in [0, 31, 32, 63] {
        assert!(set.changed(p, 256));
        set.remember(p, stamp, 42, 0, 3);
        assert_eq!(set.source(p, stamp, 42, 0), Some(3));
        assert_eq!(set.source(p, 0, 42, 0), None);
        assert_eq!(set.source(p, stamp + 1, 42, 0), None);
        assert_eq!(set.source(p, stamp, 41, 0), None);
        assert_eq!(set.source(p, stamp, 42, 16), None);
        assert!(!set.changed(p, 256));
        assert_eq!(set.source(p, stamp, 42, 0), None);
        set.remember(p, stamp, 42, 512, 0);
        assert_eq!(set.source(p, stamp, 42, 512), Some(0));
        assert_eq!(set.source(p, stamp, 42, 768), None);
    }
    assert_eq!(set.src_mask, 0x8000_0001_8000_0001);
    set.anew(9);
    assert_eq!(set.src_mask, 0);
    assert_eq!(set.source(63, stamp, 42, 512), None);
    assert!(set.changed(63, 256));
}

#[test]
fn run_keys_mask_only_unreferenced_tables_for_every_slot_mapping() {
    let slots = [0, 65, 131, 254];
    let mut roots = Roots { tables: slots.map(|s| (1, s)), ..Default::default() };
    let tables = [11, 22, 33, 44].map(|stamp| Table { stamp, ..Default::default() });
    for _ in 0..4 {
        for mask in 1..16 {
            let used: Vec<_> = (0..4).filter(|i| mask & (1 << i) != 0).map(|i| slots[i]).collect();
            let run = test_run(&used);
            for slot in 0..=255 {
                assert_eq!(run.uses_slot(slot), used.contains(&slot));
            }
            let key = RunKey::new(&run, &roots, &tables, true, None, false);
            for i in 0..4 {
                let reads = used.iter().any(|&s| roots.table_at(s) == Some(i));
                assert_eq!(key.stamps[i], if reads { tables[i].stamp } else { 0 });
            }
            assert_eq!(RunKey::new(&run, &roots, &tables, false, None, false).stamps, [11, 22, 33, 44]);
        }
        roots.tables.rotate_left(1);
    }
}

#[test]
fn run_keys_distinguish_missing_and_remapped_slots_and_keep_shifts() {
    let run = test_run(&[2, 5, 2]);
    let mut roots = Roots { tables: [(1, 3), (2, 2), (3, 5), (0, 2)], ..Default::default() };
    let mut tables = [10, 11, 12, 0].map(|stamp| Table { stamp, ..Default::default() });
    let key = |roots: &Roots, tables: &[Table; 4]| RunKey::new(&run, roots, tables, true, None, false);
    let mut runs = Map::default();
    runs.insert(key(&roots, &tables), (456, 0xabcd));
    for stamp in 20..1020 {
        tables[0].stamp = stamp;
        assert_eq!(runs.get(&key(&roots, &tables)), Some(&(456, 0xabcd)));
    }
    tables[1].stamp += 1;
    assert!(!runs.contains_key(&key(&roots, &tables)));
    tables[1].stamp -= 1;
    roots.tables.swap(1, 2);
    assert!(!runs.contains_key(&key(&roots, &tables)));
    roots.tables.swap(1, 2);
    roots.tables[1].0 = 0;
    assert_eq!(key(&roots, &tables).stamps, [0, 0, 12, 0]);
    assert!(!runs.contains_key(&key(&roots, &tables)));
}

#[test]
fn watched_runs_share_only_list_dependencies_for_the_same_program() {
    let roots = Roots { tables: [(1, 1), (2, 0), (0, 0xff), (0, 0xff)], ..Default::default() };
    let run = test_run(&[0, 0]);
    let key = |dirty, program, live| {
        let tables = [dirty, 42, 0, 0].map(|stamp| Table { stamp, ..Default::default() });
        RunKey::new(&run, &roots, &tables, true, Some(program), live)
    };
    assert_eq!(key(1, 7, false), key(2, 7, false));
    assert_ne!(key(1, 7, false), key(2, 8, false));
    assert_ne!(key(1, 7, true), key(2, 7, true));
    assert_ne!(key(0, 7, true), key(0, 7, false));
    assert_ne!(key(1, overlap::MEASURES, false), key(2, overlap::MEASURES, false));
}

#[test]
fn resolve_grid_must_match_this_dispatch_and_cover_every_row() {
    let full = [480, 540, 1];
    assert_eq!(resolve_rows(full, [3840.0, 2160.0]), Some(270));
    for h in 1..=D3D12_REQ_TEXTURE2D_U_OR_V_DIMENSION {
        let rows = resolve_rows([241, h.div_ceil(4), 1], [1921.0, h as f32]);
        assert_eq!(rows, (h > 4).then_some(h.div_ceil(8)), "height {h}");
    }
    assert_eq!(resolve_rows(full, [2560.0, 1440.0]), None);
    assert_eq!(resolve_rows([320, 360, 1], [2560.0, 1440.0]), Some(180));
    for grid in [[479, 540, 1], [480, 270, 1], [480, 541, 1], [480, 540, 2], [480, 540, 0]] {
        assert_eq!(resolve_rows(grid, [3840.0, 2160.0]), None);
    }
    for bad in [0.0, -1.0, 2159.5, f32::NAN, f32::INFINITY, 1e20] {
        assert_eq!(resolve_rows(full, [3840.0, bad]), None);
    }
}

#[test]
fn resolve_uses_only_the_shipped_pack_program() {
    use super::desc::Stage;
    let path = pack::tests::real();
    if !path.exists() {
        return;
    }
    let pack = pack::Pack::open(&path).unwrap();
    let original = pack.second(GI_RESOLVE, Stage::Compute, pack::TITLES).unwrap().unwrap();
    assert!(!shipped_resolve(&original.code));
    let selected = pack.program(GI_RESOLVE, Stage::Compute).unwrap();
    if !super::theirs::wanted(GI_RESOLVE) {
        assert!(shipped_resolve(&selected.code));
        let mut other = selected.code.to_vec();
        other[4] ^= 1;
        assert!(!shipped_resolve(&other));
    }
    let _ = prove::asked(&pack);
    let enabled = prove::take_trim_34fb();
    println!("GI pack selected for trim: {enabled}");
    assert_eq!(enabled, !super::theirs::wanted(GI_RESOLVE) && super::dlss_inputs::says("LARP_PC_GI_34FB_TRIM") && std::env::var_os("LARP_PC_RENDER_SWAP").is_none());
    assert!(!prove::take_trim_34fb());
}

#[test]
fn reused_barrier_storage_keeps_inbox_before_context_and_drains_once() {
    let inbox = Inbox::default();
    let first = Said::First { object: 1, range: [0; 3], written: true };
    let mut storage = Vec::with_capacity(8);
    let mut memory = vec![0u64; block::GROUP_ROOM / 8 + 1];
    let b = memory.as_mut_ptr() as usize;
    for _ in 0..2 {
        inbox.put([first]);
        inbox.take_into(&mut storage);
        memory[block::GROUP_COUNT / 8] = 1;
        // SAFETY: one group of unknown kind, with room in this block for the header and the cleared counters.
        unsafe { append_waiting(b, &mut storage) };
        assert_eq!(storage, [first, Said::Everything]);
        storage.clear();
        let capacity = storage.capacity();
        inbox.take_into(&mut storage);
        // SAFETY: the same block, empty now.
        unsafe { append_waiting(b, &mut storage) };
        assert!(storage.is_empty());
        assert_eq!(storage.capacity(), capacity);
    }
}

#[test]
fn prefetch_views_identifies_only_non_null_transient_records_and_honors_switch() {
    assert!(prefetch_views_word(None));
    assert!(prefetch_views_word(Some("1")));
    assert!(prefetch_views_word(Some("on")));
    assert!(!prefetch_views_word(Some("0")));
    assert!(!prefetch_views_word(Some("off")));
    assert!(!prefetch_views_word(Some("false")));

    let base = 0x2_0000_0000u64;
    assert!(!is_non_persistent_view_record(0, base));
    assert!(!is_non_persistent_view_record(base, base));
    assert!(!is_non_persistent_view_record(base + 32 * u64::from(TITLE - 1) + 31, base));
    assert!(is_non_persistent_view_record(base + 32 * u64::from(TITLE), base));
    assert!(is_non_persistent_view_record(base.wrapping_sub(32), base));
}
