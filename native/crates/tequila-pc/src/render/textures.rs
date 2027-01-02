//! The textures the game draws into and computes, as ordinary textures of the card (`docs/PC_RENDER.md`, "Textures").
//!
//! A texture object of the title that is a target, a depth texture or one shaders write gets a texture of its own here, made from the
//! title's description when something is first done with it: it is bound as a target, copied into, or a barrier of the engine's says that
//! shaders write it next ([`Textures::of`]). The engine makes all it might ever need while it starts, 4 GB at 2560x1440, and works in half of
//! that; until then the views of it show nothing (`views.rs`). Between lists every one of them lies in the layout COMMON: shaders read it and copies take it
//! there without a barrier, on any queue (`barriers.rs` moves it out and home within a list).

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{
    AtomicBool, AtomicU8, AtomicU32, AtomicU64,
    Ordering::{AcqRel, Acquire, Relaxed, SeqCst},
};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::sync::mpsc::{RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::{HSTRING, Interface};

use super::alias::{self, Lies};
use super::card;
use super::decode::{self, Part, family, members, pc_format, typeless};
use super::engine::at;
use super::fast::Map;
use super::limit::{self, Pressure};
use super::resources::{self, Name, Way, What};
use super::sizes;
use super::slow::{self, On};
use super::space::{Space, Wants};
use crate::d3d::err;
use crate::title::get;

#[path = "textures/spare.rs"]
mod spare;

#[path = "../journal/taps/textures.rs"]
pub(crate) mod tap;

pub(crate) const TARGET: u32 = 1;
pub(crate) const DEPTH: u32 = 2;
pub(crate) const UNORDERED: u32 = 4;
/// `D3D12_RESOURCE_FLAGS` the PC knows of the title's.
const PC_FLAGS: u32 = 0xf;
/// Making a texture that takes so long is told of: whoever records waits for it.
const LONG: Duration = Duration::from_millis(5);
/// Frames after which no list uses a texture that was let go.
const FRAMES: u64 = 6;
/// Under pressure, retire unused depth twins sooner on their first stay. Once recreated,
/// keep the original exponential backoff so recurring writes do not churn allocations.
const FIRST_IDLE: u64 = 600;
const IDLE: u64 = 1800;
const DOUBLED: u32 = 4;
/// They are looked through once in so many frames, and so many bytes go at a time.
const LOOKS: u64 = 60;
const AT_ONCE: u64 = 128 << 20;
/// Frames for which a texture that was given up may be held by views of it when memory is short.
const HELD: u64 = 600;
/// Frames before twins are asked for again that could not be made.
const REFUSED: u64 = 60;
/// Of so many MiB made or given up in one frame the log hears.
const MANY: u64 = 64;
/// When so many bytes wait for their frames to pass, they go before the engine makes others ([`Textures::make_room`]).
fn waiting_bytes(trim: bool) -> u64 {
    if trim { 96 << 20 } else { 256 << 20 }
}
/// Only changes when we ask for the existing all-lists check. Never expire a live target, its twins or an in-place copy by age.
fn waiting_limit(ordinary: u64, pressure: Pressure, enabled: bool) -> u64 {
    if enabled && pressure == Pressure::Tight { ordinary.min(64 << 20) } else { ordinary }
}

/// Depth formats and the typeless ones shaders read them through.
const DEPTH_FORMATS: [(u32, u32); 4] = [(20, 19), (40, 39), (45, 44), (55, 53)];
/// Formats shaders cannot write, and the ones they write them through.
const SRGB: [(u32, u32); 3] = [(29, 28), (91, 87), (93, 88)];
/// Formats the title writes as whole numbers and reads as another family (written, read).
const CASTS: [(u32, u32); 1] = [(42, 67)];
/// Formats some cards do not both render to and let shaders write, and what stands in.
const STAND_INS: [(u32, u32); 3] = [(86, 28), (115, 28), (67, 10)];

/// The first frames, in which the game makes what it has for good.
const REST_START: u64 = 600;
/// A large target nothing used for so many frames is given back ([`Textures::rest`]), and so often that is looked for.
const REST_IDLE: u64 = 300;
const REST_LOOK: u64 = 30;

/// Lock-free ring size for tracking ready-table borrows by `Tex::id`.
const USED_RING: usize = 8192;
/// Smaller alias-pool render targets are not worth reclaiming individually.
pub(super) const COLD_MIN_BYTES: u64 = 1 << 20;
/// How often cold alias-pool render targets are checked in world play, and per-sweep bounds.
const COLD_LOOK: u64 = 60;
const COLD_BATCH_TARGETS: usize = 2;
const COLD_BATCH_TARGETS_URGENT: usize = 6;
/// Active world-play rest windows before cold reclamation:
/// - `< 10 GiB` cards: 1,200 world frames (~40–45 s), or 900 (~30–35 s) when `Pressure::Tight`.
/// - `>= 10 GiB` cards: 1,800 world frames (~60 s, matching `IDLE`), or 900 when `Pressure::Tight`.
pub(super) const COLD_REST_TIGHT: u64 = 1200;
pub(super) const COLD_REST_TIGHT_PRESSURE: u64 = 900;
pub(super) const COLD_REST_ROOMY: u64 = 1800;
pub(super) const COLD_REST_ROOMY_PRESSURE: u64 = 900;
/// A target that came back waits twice as long after each return before it may go again, so often at the most.
const COLD_DOUBLED: u32 = 3;
/// Targets and depth textures from this size on are to stay on the card ([`keep_target`]).
const KEEP_TARGET_BYTES: u64 = 8 << 20;

/// A return this many frames or fewer before play stops belongs to what stopped it: the map and the menus ask for
/// their targets while the last frames of the world are still drawn.
pub(super) const COLD_LEAVING: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColdMode {
    Off,
    Auto,
    Always,
}

fn cold_mode_of(cold: Option<&str>, guard_on: bool) -> ColdMode {
    match cold.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => ColdMode::Off,
        Some("always") => ColdMode::Always,
        Some("1" | "on" | "true" | "yes" | "auto") => ColdMode::Auto,
        _ if guard_on => ColdMode::Auto,
        _ => ColdMode::Off,
    }
}

pub(super) fn cold_mode() -> ColdMode {
    static MODE: OnceLock<ColdMode> = OnceLock::new();
    *MODE.get_or_init(|| cold_mode_of(std::env::var("LARP_COLD_TARGETS").ok().as_deref(), super::pressure::enabled()))
}

pub(super) fn cold_base_rest(tight_card: bool, pressure: Pressure) -> u64 {
    match (tight_card, pressure == Pressure::Tight) {
        (true, true) => COLD_REST_TIGHT_PRESSURE,
        (true, false) => COLD_REST_TIGHT,
        (false, true) => COLD_REST_ROOMY_PRESSURE,
        (false, false) => COLD_REST_ROOMY,
    }
}

/// How often it is looked for targets nothing is left of ([`Textures::dead_go`]), and how many and how much go at a time.
const DEAD_LOOK: u64 = 150;
const DEAD_MOST: usize = 16;
const DEAD_BYTES: u64 = 64 << 20;
const DEAD_LEAST: u64 = 1 << 20;
/// Frames of the world nobody uses such a one before it goes: with every page written over, where there is room, and where memory is short; where others
/// were written over its addresses; and where it was never written at all.
const BURIED_EARLY: u64 = 300;
const BURIED: u64 = 600;
const OVER: u64 = 3600;
const UNWRITTEN: u64 = 120;
/// So often it is looked for targets that can share memory, and so much changes places at a time.
const GATHER_LOOK: u64 = 60;
const GATHER_BYTES: u64 = 128 << 20;

/// Which targets give their memory back though their objects stay (from Xiaohu v4.2.4, GPL-3.0-or-later: see [`alias`]). Each on by its own switch, or by
/// `LARP_PC_VRAM_PACK`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Dead {
    /// `LARP_PC_FREE_DEAD_TARGETS`: another was written over its addresses, and the card is short.
    over: bool,
    /// `LARP_PC_DEAD_BY_PAGES`: no page of it is left, and the card is short.
    pages: bool,
    /// `LARP_PC_FREE_DEAD_PROACTIVE`: no page of it is left, on a card with room as well.
    early: bool,
    /// `LARP_PC_LAZY_UAV_BIRTH`: it was made for a barrier or a view, and nothing was ever written into it.
    unwritten: bool,
}

impl Dead {
    fn asked() -> Dead {
        use limit::in_pack;
        let over = in_pack(limit::FREE_DEAD);
        Dead { over, pages: in_pack(limit::BY_PAGES), early: in_pack(limit::PROACTIVE), unwritten: in_pack(limit::LAZY_UAV) }
    }

    fn any(self) -> bool {
        self != Dead::default()
    }

    fn by_pages(self) -> bool {
        self.pages || self.early
    }

    /// For how many frames of the world nobody has used one that goes now. `None`: it stays.
    fn after(self, short: bool, quiet: u64, unwritten: bool, buried: bool, over: bool) -> Option<u64> {
        let rules = [
            (self.unwritten && unwritten, UNWRITTEN),
            (self.early && buried, BURIED_EARLY),
            (self.pages && short && buried, BURIED),
            (self.over && short && over, OVER),
        ];
        rules.into_iter().find(|&(holds, after)| holds && quiet >= after).map(|(_, after)| after)
    }
}

/// Whether somebody needs the pages behind the targets. (Before the card is known they are written down in any case.)
pub(super) fn wants_pages() -> bool {
    static WANTS: OnceLock<bool> = OnceLock::new();
    if card::get().is_none() {
        return true;
    }
    *WANTS.get_or_init(|| alias::enabled() || Dead::asked().by_pages())
}

#[derive(Clone, Copy, Default)]
struct ColdMeta {
    evicted: bool,
    tight_card: bool,
    pinned: bool,
    returns: u32,
    soon_returns: u32,
    evicted_at: u64,
    /// The frame of the last return that counted, and `returns`, `soon_returns` and `pinned` before it.
    counted: Option<(u64, u32, u32, bool)>,
}

/// What one look for cold targets may take.
#[derive(Clone, Copy, Debug)]
struct Sweep {
    cap_bytes: u64,
    /// How much has to go (`u64::MAX`: all the sweep may take).
    excess: u64,
    batch: usize,
    /// Targets that came back and are pinned may go too, once nothing else that is cold is left.
    last_resort: bool,
}

/// A large target or depth texture counts for more than what Direct3D gives it by itself when the card has not enough for everybody: what is
/// drawn to in ordinary memory stalls every frame. `LARP_PC_RT_RESIDENCY_PRIORITY=0`: as Direct3D made it. (If it fails it counts as it did.)
fn keep_target(device: &ID3D12Device10, resource: &ID3D12Resource, bytes: u64) {
    static ON: OnceLock<bool> = OnceLock::new();
    if bytes < KEEP_TARGET_BYTES || !*ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RT_RESIDENCY_PRIORITY")) {
        return;
    }
    let (Ok(device), Ok(memory)) = (device.cast::<ID3D12Device1>(), resource.cast::<ID3D12Pageable>()) else { return };
    // SAFETY: a live resource of this device's; both lists live for the call.
    let raised = unsafe { device.SetResidencyPriority(1, &Some(memory), &D3D12_RESIDENCY_PRIORITY_HIGH) };
    #[cfg(test)]
    tests::KEPT_TARGETS.set(tests::KEPT_TARGETS.get() + u32::from(raised.is_ok()));
    let _ = raised;
}

/// `LARP_PC_RENDER_IDLE_TARGETS=1`: opt-in release of idle 4K targets (off by default because persistent-descriptor sampling is not tracked on the CPU).
fn asked_to_rest(said: Option<&str>) -> bool {
    said.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

/// The size the engine draws its interface in, and the map with it. (Others as large stay: it fills one of 4096x4096 once and reads it from then on.)
const INTERFACE: (u64, u32) = (3840, 2160);

/// Whether a texture made in frame `frame` may be given back when it is idle.
fn may_rest(title: &Shape, in_place: bool, frame: u64) -> bool {
    frame >= REST_START && (title.width, title.height) == INTERFACE && title.depth <= 1 && title.mips <= 1 && title.drawn() && !in_place
}

/// The clear describes a concrete view of the allocation, including on a typeless retry.
fn clear_format(used: u32, flags: u32, casts: &[DXGI_FORMAT]) -> Option<DXGI_FORMAT> {
    let format = if flags & DEPTH != 0 {
        DEPTH_FORMATS.iter().find(|&&(typed, base)| used == typed || used == base)?.0
    } else if flags & TARGET != 0 {
        // No UNKNOWN, 96-bit RGB, depth/stencil planes, block compression or video formats.
        if matches!(used, 0 | 5..=8 | 19..=22 | 40 | 44..=47 | 55 | 70..=84 | 94..=114 | 116..) {
            return None;
        }
        if typeless(used) { members(used).next()? } else { used }
    } else {
        return None;
    };
    let format = DXGI_FORMAT(format as i32);
    (casts.is_empty() || casts.contains(&format)).then_some(format)
}

/// `Textures::of` is keyed by the API resource. The slot at +0x12 belongs to the engine
/// texture that owns it (+0x20), reached from a bound view just as in Recorder::clear.
///
/// # Safety
/// `ctx` is this thread's graphics context, or zero. `trackers` names the live table
/// global, with its u16 slot limit eight bytes before it (mips::Globals::tracked).
unsafe fn tracked_clear(ctx: usize, trackers: usize, api: usize, depth: bool) -> Option<D3D12_CLEAR_VALUE_0> {
    if ctx == 0 || trackers == 0 || api == 0 {
        return None;
    }
    // SAFETY: only follow views in the active graphics context, and only the matching
    // texture's live slot. Copy the value now, without retaining any engine pointers.
    unsafe {
        if get::<u8>(ctx + 0x1220c) != 1 {
            return None;
        }
        let (first, count) = if depth { (at::DEPTH, 1) } else { (at::TARGETS, get::<u32>(ctx + at::TARGET_COUNT).min(8) as usize) };
        let object = (0..count).find_map(|i| {
            let view = get::<usize>(ctx + first + 8 * i);
            if view == 0 {
                return None;
            }
            let texture = get::<usize>(view + 8);
            (texture != 0 && get::<usize>(texture + 0x20) == api).then_some(texture)
        })?;
        let slot = get::<u16>(object + 0x12);
        if slot == 0 || slot > get::<u16>(trackers - 8) {
            return None;
        }
        let table = get::<usize>(trackers);
        if table == 0 {
            return None;
        }
        let tracker = get::<usize>(table + 8 * usize::from(slot - 1));
        if tracker == 0 {
            return None;
        }
        let at = tracker + 0x84 + 0x60 * usize::from(get::<u16>(tracker + 0x80));
        if depth {
            let value = get::<f32>(at);
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return None;
            }
            Some(D3D12_CLEAR_VALUE_0 { DepthStencil: D3D12_DEPTH_STENCIL_VALUE { Depth: value, Stencil: get::<u8>(at + 4) } })
        } else {
            Some(D3D12_CLEAR_VALUE_0 { Color: get::<[f32; 4]>(at) })
        }
    }
}

/// The title's description of a texture, read out of `D3D12_RESOURCE_DESC`'s words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub(crate) dimension: u32,
    pub(crate) width: u64,
    pub(crate) height: u32,
    /// Slices, or a volume's depth.
    pub(crate) depth: u32,
    pub(crate) mips: u32,
    pub(crate) format: u32,
    pub(crate) samples: u32,
    pub(crate) flags: u32,
}

impl Shape {
    pub(crate) fn of(words: &[u32; 14]) -> Shape {
        Shape {
            dimension: words[0],
            width: u64::from(words[4]) | u64::from(words[5]) << 32,
            height: words[6],
            depth: words[7] & 0xffff,
            mips: words[7] >> 16,
            format: words[8],
            samples: words[9].max(1),
            flags: words[12] & PC_FLAGS,
        }
    }
    pub(crate) fn volume(&self) -> bool {
        self.dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D.0 as u32
    }
    /// Slices a barrier or a view counts (a volume is one).
    pub(crate) fn slices(&self) -> u32 {
        if self.volume() { 1 } else { self.depth.max(1) }
    }
    /// The game draws or computes into it.
    pub(crate) fn drawn(&self) -> bool {
        self.flags & (TARGET | DEPTH | UNORDERED) != 0
    }
}

/// Where the title's processor may read a texture that the card writes: in the title's memory, row by row, as in a buffer of the card's. (On the
/// console it is the texture itself that lies there. What a frame wrote goes there at its end, `Recorder::rows_in_place`: the title looks a frame
/// or more later.) It does read there only if it knows where that is, which its object can tell ([`InPlace::wanted`]).
pub(crate) struct InPlace {
    pub(crate) rows: Rows,
    /// The title's object.
    name: Name,
    /// So many copies were made, and so many were left out.
    copies: AtomicU32,
    left: AtomicU32,
    /// So many of the copies a list for the compute queue made, of what that queue wrote. (One of the graphics queue need not find it.)
    of_compute: AtomicU32,
    /// What was written last was left out ([`GRAPHICS`] or [`COMPUTE`]: by which queue; 0: it was not).
    owed: AtomicU8,
    /// [`InPlace::NOT_YET`], [`InPlace::SHOWN`] or [`InPlace::GIVEN_UP`].
    stage: AtomicU8,
    /// Frames' ends at which the card still had memory of its own there.
    waited: AtomicU8,
    /// The last frame it was brought in, and whether a list behind a word did ([`InPlace::again`]).
    last: AtomicU64,
    /// It was brought more than once in a frame, some time.
    often: AtomicBool,
}

/// Queues, for [`InPlace::owed`].
pub(super) const GRAPHICS: u8 = 1;
pub(super) const COMPUTE: u8 = 2;
/// So many copies of a texture are made before anybody asks where it lies. (Whoever has it made and drawn into, and looks after some frames, finds
/// what he would without all this.)
const UNASKED: u32 = 64;
/// Of so many textures the log hears how the title came by their address.
const TOLD: u32 = 300;

/// For people: `LARP_PC_RENDER_ROWS_SAID=1` says each copy of those that is made.
pub(super) fn rows_watched() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_RENDER_ROWS_SAID").is_ok_and(|v| v.trim() == "1"))
}

/// Rows of a texture in the title's memory.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rows {
    pub(crate) address: u64,
    pub(crate) bytes: u64,
    pub(crate) footprint: D3D12_SUBRESOURCE_FOOTPRINT,
}

impl InPlace {
    const NOT_YET: u8 = 0;
    const SHOWN: u8 = 1;
    const GIVEN_UP: u8 = 2;
    /// So many frames' ends it waits for memory of the card's to go. (What nobody holds any more goes after six frames, see `space.rs`.)
    const WAITS: u8 = 60;

    /// The card has memory of its own there: whether that may go soon, and the rows are to be brought there at a later frame's end.
    pub(crate) fn waits(&self) -> bool {
        self.waited.try_update(AcqRel, Acquire, |n| (n < Self::WAITS).then_some(n + 1)).is_ok()
    }

    /// The title's memory there is shown to the card from now on, for as long as the engine has the texture. `Ok(false)`: not now, because the card
    /// has memory of its own there yet.
    pub(crate) fn show(&self, space: &Space) -> Result<bool, String> {
        if self.stage.load(Acquire) == Self::SHOWN {
            return Ok(true);
        }
        let shown = space.show(self.rows.address, self.rows.bytes, Wants::Buffer)?;
        if shown && self.stage.compare_exchange(Self::NOT_YET, Self::SHOWN, AcqRel, Acquire).is_err() {
            // (Another list was first, or it was given up meanwhile.)
            space.no_longer(self.rows.address, self.rows.bytes);
        }
        Ok(shown)
    }

    /// It is brought in `frame` (counted from 1), behind a word if that may be (`goes_late`). Whether it goes with its list instead, because it is one that
    /// is written more than once in a frame; and whether something of this frame's may yet come behind this.
    pub(super) fn again(&self, frame: u64, goes_late: bool) -> [bool; 2] {
        let mut late = false;
        let first = self.last.try_update(AcqRel, Acquire, |was| {
            late = was == frame << 1 | 1;
            (was >> 1 != frame).then_some(frame << 1 | u64::from(goes_late && !self.often.load(Relaxed)))
        });
        if first.is_err() {
            self.often.store(true, Relaxed);
        }
        [self.often.load(Relaxed), first.is_err() && late]
    }

    pub(crate) fn given_up(&self) -> bool {
        self.stage.load(Acquire) == Self::GIVEN_UP
    }

    /// Somebody has the address, or could have it.
    pub(super) fn asked(&self) -> bool {
        self.name.asked().is_some_and(|(way, _)| way != Way::NotSoFar)
    }

    /// Whether what the card writes is to be there for the title's processor.
    pub(super) fn wanted(&self) -> bool {
        self.copies.load(Relaxed) < UNASKED || self.asked()
    }

    /// How the title came by the address, for the log.
    fn way(&self) -> String {
        let Some((way, by)) = self.name.asked() else { return "its object is gone".into() };
        let way = match way {
            Way::NotSoFar => return format!("nobody asked for its address so far, and unless somebody does only the first {UNASKED} copies are made"),
            Way::Made => return "whoever had it made may have its address".into(),
            Way::Address => "its address was asked for",
            Way::Lock => "it was locked",
        };
        let by: Vec<_> = by.iter().take_while(|&&at| at != 0).map(|at| format!("{at:#x}")).collect();
        if by.is_empty() { way.into() } else { format!("{way} at title+{}", by.join(" < ")) }
    }

    /// The engine gave the texture up. Whether the memory was shown for it.
    fn give_up(&self) -> bool {
        self.stage.swap(Self::GIVEN_UP, AcqRel) == Self::SHOWN
    }
}

/// A texture of ours.
pub(crate) struct Tex {
    pub(super) map_layout: Option<&'static super::map_resolution::Layout>,
    pub(crate) resource: ID3D12Resource,
    /// At home it is in `DIRECT_QUEUE_COMMON`, not in `COMMON`: a target or depth, where nothing runs but on the graphics queue.
    pub(crate) near: bool,
    /// Told apart for good (an object's address is used again).
    pub(crate) id: u32,
    /// The title's description it was made from.
    pub(crate) title: Shape,
    /// The card's format, and those it may be viewed in besides.
    pub(crate) format: u32,
    pub(crate) casts: Cow<'static, [u32]>,
    /// Its flags on the card.
    pub(crate) flags: u32,
    pub(crate) planes: u32,
    /// What shaders write in place of a depth texture the title says they write. None: it is no such texture.
    beside: Option<Box<Beside>>,
    /// What the lamps' ray-traced shadows remember behind an atlas of theirs ([`Textures::lamp_history`]), once it was asked for. None: it is not to
    /// be had. Changes under the lock of the live textures only, as the twins do.
    lamps: OnceLock<Option<LampHistory>>,
    /// Memory of the card behind the texture itself ([`Tex::bytes`]).
    own_bytes: u64,
    pub(crate) in_place: Option<InPlace>,
    /// How the title lays it out in its memory (`D3D12_TEXTURE_LAYOUT`, its own numbers and all).
    pub(crate) laid: u32,
    /// Title address of the texture object, and whether it lies in the console alias pool (`system::memory::in_pool`).
    pub(crate) address: u64,
    pub(crate) in_alias_pool: bool,
    /// A window has shown it: it stays for good.
    pub(crate) presented: AtomicBool,
    /// It may be given back when it is idle ([`may_rest`] or cold alias-pool reclamation).
    pub(crate) rests: bool,
    /// The last frame something used it.
    used: AtomicU64,
    /// The last active world-play frame something used it.
    play_used: AtomicU64,
    /// The engine let it go: it goes [`FRAMES`] later ([`Tex::still`]).
    let_go: AtomicBool,
    /// Who writes it, and when.
    pub(super) watch: alias::Watch,
    /// The memory it takes turns in with others, and the pages it was chosen by.
    pub(super) shares: Option<Shares>,
    /// Where the engine has it ([`Textures::place_of`]; `None`: nobody asked yet), and the pages behind it as of so many changes of theirs.
    lies_at: OnceLock<(u64, u64)>,
    pages: Mutex<Option<(u64, Option<Arc<[u64]>>)>>,
}

pub(super) struct Shares {
    pub(super) slot: Arc<alias::Slot>,
    pages: Arc<[u64]>,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Tex {}
// SAFETY: as above.
unsafe impl Sync for Tex {}

/// As many 32-bit numbers as a texture has texels. It stays in the layout for unordered access, and goes with the texture.
struct LampHistory {
    resource: ID3D12Resource,
    bytes: u64,
}

/// The card has no depth texture that shaders write. They write these of the same texels, one for each plane, which lie at home as well; the copies
/// there and back are made where the engine says who comes next (`layouts.rs`). Between lists the texels are the depth texture's: nothing is lost with
/// these. Whoever records a list that names them holds them.
pub(crate) struct Twins {
    planes: [Option<ID3D12Resource>; 2],
    /// Memory of the card behind them.
    bytes: u64,
}

// SAFETY: D3D12 resources are free-threaded.
unsafe impl Send for Twins {}
// SAFETY: as above.
unsafe impl Sync for Twins {}

impl Twins {
    pub(crate) fn plane(&self, plane: u32) -> Option<&ID3D12Resource> {
        self.planes.get(plane as usize)?.as_ref()
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &ID3D12Resource> {
        self.planes.iter().flatten()
    }
}

/// The place for the [`Twins`] of a depth texture. Most of those the title says shaders write are never written: the twins are made when a barrier or a
/// draw's own view says that it comes to that ([`Textures::to_write`]).
#[derive(Default)]
struct Beside {
    /// Changes under the lock of the live textures only, while the texture is one: its bytes stay what they are once it is given up.
    twins: RwLock<Option<Arc<Twins>>>,
    /// Whoever makes them or takes them away has this until the views are told.
    making: Mutex<()>,
    /// They are there, and so are the views of them.
    ready: AtomicBool,
    /// The frame in which shaders were last to write them.
    used: AtomicU64,
    /// So often they went because nobody wrote them.
    went: AtomicU32,
    /// The frame after the one in which they could not be made (0: they could).
    refused: AtomicU64,
}

impl Beside {
    fn twins(&self) -> Option<Arc<Twins>> {
        self.twins.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn bytes(&self) -> u64 {
        self.twins.read().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |t| t.bytes)
    }

    /// Nobody was to write them for so long that they may go.
    fn is_idle(&self, now: u64) -> bool {
        let went = self.went.load(Relaxed).min(DOUBLED);
        let wait = if went == 0 { FIRST_IDLE } else { IDLE << went };
        now.saturating_sub(self.used.load(SeqCst)) >= wait
    }
}

/// The plain numbers shaders write in place of plane `plane` of a depth texture made in the typeless `format`.
fn twin_format(format: u32, plane: u32) -> u32 {
    match (format, plane) {
        (53, _) => 56,
        (19, 1) => 62,
        _ => 41,
    }
}

impl Tex {
    /// One that was remembered from a frame before, for a list that is recorded now. `None`: it is gone, or the engine let it go. Such a one is there
    /// for [`FRAMES`] more, which the lists begun before need; one begun with it now may reach the card after that.
    pub(super) fn still(of: &Weak<Tex>) -> Option<Arc<Tex>> {
        of.upgrade().filter(|t| !t.let_go.load(Relaxed))
    }

    pub(crate) fn depth(&self) -> bool {
        self.flags & DEPTH != 0
    }

    /// It is used in a way that allows no sharing of its memory: it is not chosen for that, and parts from those it shares with.
    pub(super) fn stays_alone(&self) {
        self.watch.never();
        if let Some(shares) = &self.shares {
            shares.slot.breaks();
        }
    }

    /// Shaders may write it. (Whether there is something to write by now is another matter: [`Self::twins`].)
    pub(crate) fn written(&self) -> bool {
        self.flags & UNORDERED != 0 || self.beside.is_some()
    }

    /// Shaders write other textures in its place.
    pub(crate) fn has_beside(&self) -> bool {
        self.beside.is_some()
    }

    /// Those, if they are there.
    pub(crate) fn twins(&self) -> Option<Arc<Twins>> {
        self.beside.as_ref()?.twins()
    }

    /// Memory of the card behind it, its twins and its history.
    pub(crate) fn bytes(&self) -> u64 {
        let lamps = self.lamps.get().and_then(Option::as_ref).map_or(0, |h| h.bytes);
        self.own_bytes + self.beside.as_ref().map_or(0, |b| b.bytes()) + lamps
    }

    /// What the lamps' shadows remember behind it, if they ever wrote it.
    pub(super) fn lamp_history(&self) -> Option<&ID3D12Resource> {
        self.lamps.get()?.as_ref().map(|h| &h.resource)
    }

    /// The texture a view for shaders is of, whose plane is `plane`. `None`: what they would write is not there.
    #[cfg(test)]
    pub(crate) fn viewed(&self, unordered: bool, plane: u32) -> Option<ID3D12Resource> {
        if unordered && self.has_beside() { self.twins()?.plane(plane).cloned() } else { Some(self.resource.clone()) }
    }

    fn requested(&self) -> Shape {
        self.map_layout.map_or(self.title, |layout| layout.logical(self.title))
    }

    /// Whether it is what the title's description asks for. (The number of levels may be given as "all".)
    pub(crate) fn fits(&self, shape: &Shape) -> bool {
        Shape { mips: shape.mips, ..self.requested() } == *shape
    }

    /// The format a view asks for, as the card can show it of this texture; `None`: it cannot.
    pub(super) fn view_format(&self, asked: u32, unordered: bool, plane: u32) -> Option<u32> {
        let mut f = pc_format(asked);
        if unordered && self.beside.is_some() {
            // (Its depth format, or none: the plain numbers. 16-bit depth beside a stencil is 32-bit here, the same number.)
            let plain = twin_format(self.format, plane);
            let own = f == 0 || f == self.format || matches!(f, 20..=22 | 40 | 55) || (self.format, plane, f) == (19, 0, 56);
            let f = if own { plain } else { f };
            return (family(f) == family(plain)).then_some(f);
        }
        if self.depth() {
            // Each plane is read in the one colour format it has.
            return Some(match (self.format, plane) {
                (19, 1) => 22,
                (44, 1) => 47,
                (19, _) if f == 22 => 22,
                (44, _) if f == 47 => 47,
                (19, _) => 21,
                (44, _) => 46,
                (39, _) => 41,
                (53, _) => 56,
                _ => return None,
            });
        }
        if f == 0 {
            // Nerr 7.1 (7c50a66, GPL-3.0-or-later). Storage may be linear even though the title expects sRGB.
            static SRGB_DEFAULT: OnceLock<bool> = OnceLock::new();
            let title_fmt = pc_format(self.title.format);
            f = if asked == 0 && self.flags & UNORDERED != 0
                && let Some(&(_, plain)) = SRGB.iter().find(|&&(srgb, _)| srgb == title_fmt)
                && *SRGB_DEFAULT.get_or_init(|| super::dlss_inputs::says("LARP_PC_SRGB_DEFAULT_VIEW"))
            {
                // The fallback allocation can be typeless. Both defaults must be typed.
                if unordered { plain } else { title_fmt }
            } else {
                self.format
            };
        }
        if unordered && let Some(&(_, plain)) = SRGB.iter().find(|&&(s, _)| s == f) {
            f = plain;
        }
        if f == self.format && !typeless(f) || self.casts.contains(&f) {
            return Some(f);
        }
        if STAND_INS.iter().any(|&(of, by)| of == f && by == self.format) {
            return Some(self.format);
        }
        // A typeless texture shows as any of its family.
        (typeless(self.format) && family(f) == self.format && f != self.format).then_some(f)
    }

    /// Whether a view of this dimension can be of it (`D3D12_SRV_DIMENSION`; those for shaders' writes and for targets have the same numbers). One
    /// that cannot takes the card down.
    fn shows_as(&self, dimension: u32) -> bool {
        let t = &self.title;
        let flat = |samples: bool| t.dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D.0 as u32 && (t.samples > 1) == samples;
        match dimension {
            2 | 3 => t.dimension == D3D12_RESOURCE_DIMENSION_TEXTURE1D.0 as u32,
            4 | 5 => flat(false),
            6 | 7 => flat(true),
            8 => t.volume(),
            9 | 10 => flat(false) && t.depth >= 6 && t.width == u64::from(t.height),
            _ => false,
        }
    }

    /// The whole texture as a shader view's words, for a view with none of its own.
    fn whole(&self, unordered: bool) -> [u32; 10] {
        let array = self.title.slices() > 1;
        let kind = match (self.title.dimension, array, self.title.samples > 1) {
            (2, false, _) => 2,
            (2, true, _) => 3,
            (4, _, _) => 8,
            (_, false, false) => 4,
            (_, true, false) => 5,
            (_, false, true) => 6,
            (_, true, true) => 7,
        };
        let mut w = [0u32; 10];
        w[1] = kind;
        if unordered {
            match kind {
                8 => w[4] = u32::MAX,
                3 | 5 => w[4] = self.title.slices(),
                7 => w[3] = self.title.slices(),
                _ => {}
            }
        } else {
            w[2] = D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING;
            match kind {
                7 => w[5] = self.title.slices(),
                6 => {}
                3 | 5 => (w[5], w[7]) = (u32::MAX, self.title.slices()),
                _ => w[5] = u32::MAX,
            }
        }
        w
    }

    /// A shader (`unordered`: unordered access) view's words as the card takes them, and the part of the texture they name.
    pub(crate) fn view(&self, words: Option<&[u32; 10]>, unordered: bool) -> Option<([u32; 10], Part)> {
        if unordered && !self.written() {
            return None;
        }
        let mut w = words.copied().unwrap_or_else(|| self.whole(unordered));
        if !self.shows_as(w[1]) {
            return None;
        }
        let depth = if self.title.volume() { self.title.depth } else { self.title.slices() };
        let mut part = decode::part(&w, unordered, self.title.mips, depth, self.title.volume())?;
        if part.plane >= self.planes {
            return None;
        }
        // Resolve a stencil format before choosing the writable twin. The title can leave
        // PlaneSlice at zero even for format 120 (PC 22). The twin itself has only plane zero.
        let format = pc_format(w[0]);
        let bytes = matches!(format, 60..=62);
        if self.planes == 2 && (bytes || matches!((self.format, format), (19, 22) | (44, 47))) {
            part.plane = 1;
        }
        w[0] = self.view_format(w[0], unordered, part.plane)?;
        if !self.depth() {
            return Some((w, part));
        }
        if unordered {
            // (What shaders write has one plane.)
            match w[1] {
                4 => w[3] = 0,
                5 => w[5] = 0,
                _ => {}
            }
        } else if matches!(w[0], 22 | 47) {
            part.plane = 1;
            match w[1] {
                4 => w[6] = 1,
                5 => w[8] = 1,
                _ => {}
            }
            if bytes {
                // The card shows a stencil in green, a view of plain bytes has it in red.
                let of = |n: u32| [1, 4, 4, 5, 4, 5, 6, 7][(w[2] >> (3 * n) & 7) as usize] << (3 * n);
                w[2] = w[2] & !0xfff | of(0) | of(1) | of(2) | of(3);
            }
        }
        Some((w, part))
    }

    /// The words of a target view (`depth`: a depth view) and the part they name.
    pub(crate) fn target_view(&self, words: Option<&[u32; 6]>, depth: bool) -> Option<([u32; 6], Part)> {
        if self.flags & if depth { DEPTH } else { TARGET } == 0 {
            return None;
        }
        let slices = self.title.slices();
        let multi = self.title.samples > 1;
        let mut w = words.copied().unwrap_or_else(|| {
            let mut w = [0u32; 6];
            if depth {
                w[1] = match (slices > 1, multi) {
                    (false, false) => 3,
                    (true, false) => 4,
                    (false, true) => 5,
                    (true, true) => 6,
                };
                match w[1] {
                    4 => w[5] = slices,
                    6 => w[4] = slices,
                    _ => {}
                }
            } else {
                w[1] = match (self.title.volume(), slices > 1, multi) {
                    (true, _, _) => 8,
                    (_, false, false) => 4,
                    (_, true, false) => 5,
                    (_, false, true) => 6,
                    (_, true, true) => 7,
                };
                match w[1] {
                    5 | 8 => w[4] = if w[1] == 8 { u32::MAX } else { slices },
                    7 => w[3] = slices,
                    _ => {}
                }
            }
            w
        });
        // (The dimensions of depth views are one behind.)
        if !self.shows_as(w[1] + u32::from(depth)) {
            return None;
        }
        let part = |mip: u32, first: u32, count: u32| -> Option<Part> {
            let count = if count == u32::MAX { slices.checked_sub(first)? } else { count };
            (mip < self.title.mips.max(1) && count > 0 && first < slices && count <= slices - first)
                .then_some(Part { first_mip: mip, mips: 1, first_slice: first, slices: count, plane: 0 })
        };
        let part = if depth {
            // (Word 2: the flags.)
            match w[1] {
                1 | 3 => part(w[3], 0, 1),
                2 | 4 => part(w[3], w[4], w[5]),
                5 => part(0, 0, 1),
                6 => part(0, w[3], w[4]),
                _ => None,
            }
        } else {
            match w[1] {
                2 | 4 | 8 => part(w[2], 0, 1),
                3 | 5 => part(w[2], w[3], w[4]),
                6 => part(0, 0, 1),
                7 => part(0, w[2], w[3]),
                _ => None,
            }
        }?;
        w[0] = if depth {
            DEPTH_FORMATS.iter().find(|&&(_, typeless)| typeless == self.format).map(|&(typed, _)| typed).unwrap_or(self.format)
        } else {
            self.view_format(w[0], false, 0)?
        };
        Some((w, part))
    }
}

/// What the card says of formats, asked once.
struct Cards {
    /// Of [`STAND_INS`]: whether the other one is needed.
    stand_in: [bool; 3],
    /// See [`Textures::on_one_queue`].
    one_queue: bool,
    device: ID3D12Device10,
    share_casts: bool,
    sizes: AllocationSizes,
    copies: Option<Copies>,
    /// `LARP_PC_TARGET_SPARE=0`: none.
    spares: Option<spare::Spares>,
}

/// A texture of the title's in a format and with flags of the card's.
fn description(title: &Shape, format: u32, flags: u32) -> D3D12_RESOURCE_DESC1 {
    D3D12_RESOURCE_DESC1 {
        Dimension: D3D12_RESOURCE_DIMENSION(title.dimension as i32),
        Width: title.width,
        Height: title.height,
        DepthOrArraySize: title.depth.max(1) as u16,
        MipLevels: title.mips as u16,
        Format: DXGI_FORMAT(format as i32),
        SampleDesc: DXGI_SAMPLE_DESC { Count: title.samples, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAGS(flags as i32),
        ..Default::default()
    }
}

/// A fresh committed resource, with exactly the same initial state and casts on either thread. Windows zeroes it: a title's texture may be
/// drawn or copied into only in part, and an optimized clear value clears nothing.
fn committed(
    device: &ID3D12Device10,
    desc: &D3D12_RESOURCE_DESC1,
    layout: D3D12_BARRIER_LAYOUT,
    list: &[DXGI_FORMAT],
    clear: Option<&D3D12_CLEAR_VALUE>,
    ahead: bool,
) -> windows::core::Result<Option<ID3D12Resource>> {
    committed_in(device, D3D12_HEAP_FLAG_NONE, desc, layout, list, clear, ahead)
}

/// [`committed`] with a say in the heap: `CREATE_NOT_ZEROED` only for what is written all over before it is first read.
fn committed_in(
    device: &ID3D12Device10,
    heap: D3D12_HEAP_FLAGS,
    desc: &D3D12_RESOURCE_DESC1,
    layout: D3D12_BARRIER_LAYOUT,
    list: &[DXGI_FORMAT],
    clear: Option<&D3D12_CLEAR_VALUE>,
    ahead: bool,
) -> windows::core::Result<Option<ID3D12Resource>> {
    let began = Instant::now();
    let create = |value: Option<&D3D12_CLEAR_VALUE>| {
        if heap == D3D12_HEAP_FLAG_NONE {
            return super::placed_rt::create(device, desc, layout, value, list);
        }
        let mut resource = None;
        // SAFETY: the description, optional clear and cast list live through creation.
        unsafe {
            device.CreateCommittedResource3(
                &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                heap,
                desc,
                layout,
                value.map(std::ptr::from_ref),
                None,
                (!list.is_empty()).then_some(list),
                &mut resource,
            )
        }.map(|()| resource)
    };
    let made = match create(clear) {
        Err(why) if clear.is_some() => {
            tracing::warn!(%why, format = desc.Format.0, "PC renderer: texture creation failed with an optimized clear, retrying without it");
            create(None)
        }
        made => made,
    };
    let took = began.elapsed();
    if took >= LONG {
        tracing::info!(ahead, "PC renderer: CreateCommittedResource3 took {:.1} ms for {}x{} format {}", took.as_secs_f64() * 1000.0, desc.Width, desc.Height, desc.Format.0);
    }
    made
}

/// The first copy into a file texture makes it the engine's own (transfer::side). These come
/// in bursts of like descriptions throughout play. Keep a few *unused* destinations ready:
/// a copy can cover just one region, so a retired resource's old pixels cannot be reused.
struct Spare {
    desc: D3D12_RESOURCE_DESC1,
    bytes: u64,
    resource: ID3D12Resource,
    since: Instant,
}

struct Copies {
    ready: Arc<Mutex<VecDeque<Spare>>>,
    requests: Option<SyncSender<(D3D12_RESOURCE_DESC1, u64)>>,
    worker: Option<std::thread::JoinHandle<()>>,
    hits: AtomicU64,
    made: Arc<AtomicU64>,
}

impl Copies {
    fn budget(pressure: Pressure, full: bool) -> u64 {
        if full { 0 } else if pressure == Pressure::Normal { 8 << 20 } else { 2 << 20 }
    }

    fn new(device: ID3D12Device10, share_casts: bool) -> Option<Self> {
        let ready = Arc::new(Mutex::new(VecDeque::<Spare>::new()));
        let made = Arc::<AtomicU64>::default();
        let (requests, receive) = sync_channel::<(D3D12_RESOURCE_DESC1, u64)>(16);
        let (pool, count) = (ready.clone(), made.clone());
        let work = move || {
            let budget = || Self::budget(limit::pressure(), limit::copies_full());
            let mut held = 0;
            loop {
                let request = if held == 0 {
                    receive.recv().map_err(|_| RecvTimeoutError::Disconnected)
                } else {
                    receive.recv_timeout(Duration::from_millis(250))
                };
                if matches!(request, Err(RecvTimeoutError::Disconnected)) {
                    break;
                }
                let limit = budget();
                let mut gone = Vec::new();
                {
                    let mut ready = pool.lock().unwrap_or_else(|e| e.into_inner());
                    held = ready.iter().map(|s| s.bytes).sum::<u64>();
                    while let Some(old) = ready.pop_front_if(|s| held > limit || s.since.elapsed() >= Duration::from_secs(10)) {
                        held -= old.bytes;
                        gone.push(old);
                    }
                }
                drop(gone);
                let Ok((desc, bytes)) = request else { continue };
                let (_, casts) = cast_formats(desc.Format.0 as u32, false, share_casts, false);
                // One producer. Other threads can only take from the reserve while the driver works.
                while held + bytes <= limit && held + bytes <= budget() {
                    if pool.lock().unwrap_or_else(|e| e.into_inner()).iter().filter(|s| s.desc == desc).count() >= 3 {
                        break;
                    }
                    let resource = match committed(&device, &desc, D3D12_BARRIER_LAYOUT_COMMON, &casts, None, true) {
                        Ok(Some(resource)) => resource,
                        other => {
                            tracing::warn!("PC renderer: could not make a copy destination ahead: {other:?}");
                            break;
                        }
                    };
                    if held + bytes > budget() {
                        break;
                    }
                    held += bytes;
                    count.fetch_add(1, Relaxed);
                    pool.lock().unwrap_or_else(|e| e.into_inner()).push_back(Spare { desc, bytes, resource, since: Instant::now() });
                }
            }
        };
        match std::thread::Builder::new().name("pc-copy-textures".into()).spawn(work) {
            Ok(worker) => Some(Self { ready, requests: Some(requests), worker: Some(worker), hits: AtomicU64::default(), made }),
            Err(why) => {
                tracing::warn!("PC renderer: cannot prepare copy destinations ahead: {why}");
                None
            }
        }
    }

    fn take(&self, desc: &D3D12_RESOURCE_DESC1) -> Option<Spare> {
        let mut ready = self.ready.try_lock().ok()?;
        let i = ready.iter().position(|s| s.desc == *desc)?;
        self.hits.fetch_add(1, Relaxed);
        ready.remove(i)
    }

    fn request(&self, desc: D3D12_RESOURCE_DESC1, bytes: u64) {
        if (1..=1 << 20).contains(&bytes) && !limit::copies_full() && let Some(send) = &self.requests {
            // A full queue loses only a prediction. The recorder never waits for the worker.
            let _ = send.try_send((desc, bytes));
        }
    }

    fn release(&self) {
        let gone = std::mem::take(&mut *self.ready.lock().unwrap_or_else(|e| e.into_inner()));
        drop(gone);
    }
}

impl Drop for Copies {
    fn drop(&mut self) {
        drop(self.requests.take());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// One cache per owning device. The entire D3D description participates in equality, including
/// the small-placement probe's alignment. Never hash struct padding or cache a rejected query.
#[derive(Clone, Copy, PartialEq)]
struct AllocationKey(D3D12_RESOURCE_DESC1);

impl Eq for AllocationKey {}

impl std::hash::Hash for AllocationKey {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        let d = &self.0;
        (d.Dimension.0, d.Alignment, d.Width, d.Height, d.DepthOrArraySize, d.MipLevels, d.Format.0, d.SampleDesc.Count, d.Flags.0).hash(h);
    }
}

#[derive(Default)]
pub(super) struct AllocationSizes {
    known: std::sync::RwLock<Map<AllocationKey, D3D12_RESOURCE_ALLOCATION_INFO>>,
    pub(super) hits: AtomicU64,
}

impl AllocationSizes {
    pub(super) fn of(&self, device: &ID3D12Device10, desc: &D3D12_RESOURCE_DESC1) -> D3D12_RESOURCE_ALLOCATION_INFO {
        let key = AllocationKey(*desc);
        let enabled = super::files::stream_opt();
        if enabled && let Some(info) = self.known.read().unwrap_or_else(|e| e.into_inner()).get(&key).copied() {
            self.hits.fetch_add(1, Relaxed);
            return info;
        }
        // SAFETY: one live description. No cache or heap lock spans the call to the driver.
        let info = unsafe { device.GetResourceAllocationInfo2(0, 1, desc, None) };
        if enabled && info.SizeInBytes != u64::MAX && info.SizeInBytes != 0 {
            let mut known = self.known.write().unwrap_or_else(|e| e.into_inner());
            if known.len() < 4096 {
                known.insert(key, info);
            }
        }
        info
    }
}

/// Keep alternate views separate from the API list, which also names the base format
/// when a castable target can be given an optimized clear. Depth takes a separate path.
type Casts = (Vec<u32>, Vec<DXGI_FORMAT>);
fn cast_formats(format: u32, unordered: bool, shared: bool, clear: bool) -> (Cow<'static, [u32]>, Cow<'static, [DXGI_FORMAT]>) {
    static FORMATS: [[OnceLock<Casts>; 4]; 100] = [const { [const { OnceLock::new() }; 4] }; 100];
    let build = || {
        let mut casts: Vec<u32> = if typeless(format) { Vec::new() } else { members(format).filter(|&m| m != format).collect() };
        if unordered {
            casts.extend(CASTS.iter().filter(|c| c.0 == format).map(|c| c.1));
        }
        let base = (clear && !casts.is_empty()).then_some(format);
        let list = casts.iter().copied().chain(base).map(|f| DXGI_FORMAT(f as i32)).collect();
        (casts, list)
    };
    if shared && let Some(entry) = FORMATS.get(format as usize) {
        let (casts, list) = entry[usize::from(unordered) + 2 * usize::from(clear)].get_or_init(build);
        (Cow::Borrowed(casts), Cow::Borrowed(list))
    } else {
        let (casts, list) = build();
        (Cow::Owned(casts), Cow::Owned(list))
    }
}

#[derive(Default)]
struct Index {
    objects: Map<u32, usize>,
    bytes: u64,
}

#[repr(align(64))]
struct LiveShard(RwLock<Map<usize, Arc<Tex>>>);

/// Sharded live-texture map. Hot reads (`of`, `get`, `still`, `id_of`, `fitting`) only lock
/// one cache-line-padded shard and never touch `index`.
///
/// Lock order: a single shard lock is always acquired before `index`, and full-table scans
/// visit shards one at a time without holding `index`.
struct LiveTable {
    shards: Box<[LiveShard]>,
    index: RwLock<Option<Index>>,
}

enum Published {
    Already(Arc<Tex>),
    New { replaced: Option<Arc<Tex>> },
}

impl LiveTable {
    fn new(sharded: bool, indexed: bool) -> Self {
        let count = if sharded { 32 } else { 1 };
        let shards = (0..count).map(|_| LiveShard(RwLock::new(Map::default()))).collect();
        Self { shards, index: RwLock::new(indexed.then(Index::default)) }
    }

    #[inline]
    fn shard(&self, object: usize) -> &RwLock<Map<usize, Arc<Tex>>> {
        let idx = (object.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 59) & (self.shards.len() - 1);
        &self.shards[idx].0
    }

    #[cfg(test)]
    fn set_indexed(&mut self, indexed: bool) {
        *self.index.get_mut().unwrap_or_else(|e| e.into_inner()) = indexed.then(Index::default);
    }

    // A concurrent creation may have won while the driver was working. Reuse
    // the probe under the write lock for both that check and publication.
    fn publish(&self, object: usize, tex: &Arc<Tex>, opt2: bool) -> Published {
        let mut by_object = self.shard(object).write().unwrap_or_else(|e| e.into_inner());
        let before = if opt2 {
            match by_object.entry(object) {
                Entry::Occupied(e) if e.get().fits(&tex.requested()) => return Published::Already(e.get().clone()),
                Entry::Occupied(mut e) => Some(e.insert(tex.clone())),
                Entry::Vacant(e) => {
                    e.insert(tex.clone());
                    None
                }
            }
        } else {
            if let Some(first) = by_object.get(&object).filter(|t| t.fits(&tex.requested())) {
                return Published::Already(first.clone());
            }
            by_object.insert(object, tex.clone())
        };
        if let Some(index) = &mut *self.index.write().unwrap_or_else(|e| e.into_inner()) {
            if let Some(old) = &before {
                index.objects.remove(&old.id);
                index.bytes -= old.bytes();
            }
            index.objects.insert(tex.id, object);
            index.bytes += tex.bytes();
        }
        Published::New { replaced: before }
    }

    fn remove(&self, object: usize, id: u32, opt2: bool) -> Option<Arc<Tex>> {
        let mut by_object = self.shard(object).write().unwrap_or_else(|e| e.into_inner());
        let tex = if opt2 {
            match by_object.entry(object) {
                Entry::Occupied(e) if e.get().id == id => e.remove(),
                _ => return None,
            }
        } else {
            if by_object.get(&object)?.id != id {
                return None;
            }
            by_object.remove(&object)?
        };
        if let Some(index) = &mut *self.index.write().unwrap_or_else(|e| e.into_inner()) {
            index.objects.remove(&id);
            index.bytes -= tex.bytes();
        }
        Some(tex)
    }

    fn add_bytes(&self, bytes: u64) {
        if let Some(index) = &mut *self.index.write().unwrap_or_else(|e| e.into_inner()) {
            index.bytes += bytes;
        }
    }

    fn sub_bytes(&self, bytes: u64) {
        if let Some(index) = &mut *self.index.write().unwrap_or_else(|e| e.into_inner()) {
            index.bytes -= bytes;
        }
    }

    fn attach_lamps(&self, t: &Tex, history: Option<LampHistory>, on_attach: impl FnOnce(&LampHistory)) {
        let mut guard = self.index.write().unwrap_or_else(|e| e.into_inner());
        if let Some(index) = guard.as_mut() {
            if !index.objects.contains_key(&t.id) || t.lamps.get().is_some() {
                return;
            }
            if let Some(h) = &history {
                on_attach(h);
                index.bytes += h.bytes;
            }
            _ = t.lamps.set(history);
            return;
        }
        drop(guard);
        // No secondary index: verify liveness across shards one at a time (never holding index).
        let is_live = self.shards.iter().any(|s| s.0.read().unwrap_or_else(|e| e.into_inner()).values().any(|l| l.id == t.id));
        if !is_live || t.lamps.get().is_some() {
            return;
        }
        // OnceLock::set guarantees at most one winner even if two threads race without index.
        if t.lamps.set(history).is_ok()
            && let Some(Some(h)) = t.lamps.get()
        {
            on_attach(h);
        }
    }

    fn remove_if(&self, object: usize, id: u32, opt2: bool, pred: impl FnOnce(&Arc<Tex>) -> bool) -> Option<Arc<Tex>> {
        let mut by_object = self.shard(object).write().unwrap_or_else(|e| e.into_inner());
        if !by_object.get(&object).is_some_and(|t| t.id == id && pred(t)) {
            return None;
        }
        let tex = if opt2 {
            match by_object.entry(object) {
                Entry::Occupied(e) if e.get().id == id => e.remove(),
                _ => return None,
            }
        } else {
            by_object.remove(&object)?
        };
        if let Some(index) = &mut *self.index.write().unwrap_or_else(|e| e.into_inner()) {
            index.objects.remove(&id);
            index.bytes -= tex.bytes();
        }
        Some(tex)
    }

    fn numbered(&self, id: u32) -> Option<Arc<Tex>> {
        let indexed = {
            let guard = self.index.read().unwrap_or_else(|e| e.into_inner());
            guard.as_ref().map(|index| index.objects.get(&id).copied())
        };
        match indexed {
            Some(Some(object)) => {
                let by_object = self.shard(object).read().unwrap_or_else(|e| e.into_inner());
                by_object.get(&object).filter(|t| t.id == id).cloned()
            }
            Some(None) => None,
            None => {
                for shard in &self.shards {
                    let by_object = shard.0.read().unwrap_or_else(|e| e.into_inner());
                    if let Some(t) = by_object.values().find(|t| t.id == id) {
                        return Some(t.clone());
                    }
                }
                None
            }
        }
    }

    fn bytes_there(&self) -> u64 {
        {
            let guard = self.index.read().unwrap_or_else(|e| e.into_inner());
            if let Some(index) = guard.as_ref() {
                return index.bytes;
            }
        }
        let mut total = 0u64;
        for shard in &self.shards {
            let by_object = shard.0.read().unwrap_or_else(|e| e.into_inner());
            total += by_object.values().map(|t| t.bytes()).sum::<u64>();
        }
        total
    }
}

/// A texture that was given up: in which frame, and whether it was to go before that has passed, but somebody had it.
struct Gone {
    frame: u64,
    held: bool,
    tex: Arc<Tex>,
}

/// One that was given up and whose frames have passed, but somebody has it yet: as a rule a view whose place the title has not given back.
struct Held {
    frame: u64,
    id: u32,
    tex: Weak<Tex>,
    /// The views were told to let it go.
    told: bool,
}

/// Only the final D3D releases can stall in VidMm. Keep neither a texture reference
/// nor any of the renderer's locks while the driver gives the memory back.
enum Release {
    Resources(Vec<(ID3D12Resource, Option<Arc<Twins>>, Option<LampHistory>)>),
    Twins(Vec<Arc<Twins>>),
    Drain(SyncSender<()>),
}

struct TextureDrops {
    send: SyncSender<Release>,
    worker: std::thread::JoinHandle<()>,
}

impl TextureDrops {
    fn new() -> Option<Self> {
        // At most two frames waiting behind the one being freed, even on a stalled driver.
        let (send, receive) = sync_channel(2);
        let work = move || {
            for batch in receive {
                match batch {
                    Release::Resources(resources) => drop(resources),
                    Release::Twins(twins) => drop(twins),
                    Release::Drain(done) => {
                        let _ = done.send(());
                    }
                }
            }
        };
        match std::thread::Builder::new().name("pc-texture-drop".into()).spawn(work) {
            Ok(worker) => Some(Self { send, worker }),
            Err(why) => {
                tracing::warn!("PC renderer: cannot release textures in the background: {why}");
                None
            }
        }
    }

    fn release(&self, done: Vec<Gone>) {
        // End weak lookups (overlap, RR) on the usual frame. If a view still owns
        // the texture, it keeps the resource and both twins just as before.
        let resources: Vec<_> = done.into_iter()
            .filter_map(|g| Arc::into_inner(g.tex).map(|t| (t.twins(), t.lamps.into_inner().flatten(), t.resource)))
            .map(|(twins, history, resource)| (resource, twins, history))
            .collect();
        if !resources.is_empty() {
            self.hand(Release::Resources(resources));
        }
    }

    fn hand(&self, batch: Release) {
        // Never wait for queue space or lose a batch. On overload, free it here.
        match self.send.try_send(batch) {
            Ok(()) => {}
            Err(TrySendError::Full(batch)) => drop(batch),
            Err(TrySendError::Disconnected(batch)) => {
                tracing::warn!("PC renderer: texture release worker stopped, freeing textures here");
                drop(batch);
            }
        }
    }

    /// Before retrying a refused allocation, reclaim even the batches already handed off.
    fn drain(&self) {
        let (done, wait) = sync_channel(0);
        if self.send.send(Release::Drain(done)).is_ok() {
            let _ = wait.recv();
        }
    }
}

/// Takes the textures with these numbers out of every view when no list is begun that the card is not through with. An error: it did not come to
/// that, and nothing was done; so many lists were not sent, and so many the card had.
type Room = dyn Fn(&HashSet<u32>) -> Result<(), [usize; 2]> + Send + Sync;

/// `LARP_PC_LAZY_DEPTH_TWINS=0`: every depth texture the title says shaders write gets its twins with it. `LARP_PC_IDLE_TEX_EVICT=0`: they stay as long
/// as it does, and a texture that was given up stays as long as a view shows it.
#[derive(Clone, Copy)]
struct Thrift {
    lazy: bool,
    evict: bool,
}

/// See the module.
pub(crate) struct Textures {
    map_colour_frame: AtomicU64,
    cards: Cards,
    opt2: bool,
    /// None when disabled or when making test textures unrelated to the engine.
    trackers: Option<usize>,
    live: LiveTable,
    /// Objects of textures the card writes, by the address of their memory: the last that was made there, and the reverse map.
    targets: RwLock<Map<u64, usize>>,
    address_of: RwLock<Map<usize, u64>>,
    /// Objects of textures that are only copied into, by the address of their memory or their handle.
    copied: RwLock<Map<u64, usize>>,
    next: AtomicU32,
    /// Those with a place in the title's memory ([`Tex::in_place`]) that the frame's lists wrote so far.
    wrote: Mutex<Vec<Arc<Tex>>>,
    /// Those somebody asked for after a copy on the compute queue was left out: whether a frame ended since, and how many copies that queue had made.
    late: Mutex<Vec<(Arc<Tex>, bool, u32)>>,
    /// Of how many the log heard ([`TOLD`]).
    told: AtomicU32,
    pub(crate) counts: Counts,
    /// The last few creations that failed, for the report.
    failed: Mutex<Vec<String>>,
    /// Released or made anew: lists in flight may still use them. The bytes of those that are not held, and with how many they do not wait for the
    /// frames.
    gone: Mutex<VecDeque<Gone>>,
    drops: Option<TextureDrops>,
    retired_bytes: Option<AtomicU64>,
    pub(super) waiting: AtomicU64,
    pub(super) enough: AtomicU64,
    room: OnceLock<Box<Room>>,
    /// The frame in which it did not come to that. (Held by whoever makes room.)
    in_vain: Mutex<Option<u64>>,
    frame: AtomicU64,
    /// Monotonic counter of rendered 3D world frames (paused in menus and loading screens).
    play_frame: AtomicU64,
    /// Whether the last frame drew the world, as `play_frame` counts them: not the map, the pause menu or a loading screen.
    in_play: AtomicBool,
    /// Lock-free table of `play_frame` stamps indexed by `tex.id % USED_RING` for ready-table borrows.
    used_by_id: Box<[AtomicU64]>,
    /// Per-object backoff and recurrence-pinning state for cold alias-pool target reclamation.
    cold_meta: Mutex<Map<usize, ColdMeta>>,
    #[cfg(test)]
    test_alias_objects: Mutex<HashSet<usize>>,
    /// Which give their memory back with nothing left in them, those that did, whether they are gone now, and how often they came back.
    dead: Dead,
    dead_meta: Mutex<Map<usize, (bool, u32)>>,
    pool: alias::Pool,
    /// Those that share memory, by their objects, and the changes of the engine's pages they were last looked at with.
    sharing: Mutex<(Vec<(usize, Weak<Tex>)>, u64)>,
    #[cfg(test)]
    test_pages: Mutex<Map<usize, Arc<[u64]>>>,
    /// Opted in ([`asked_to_rest`]).
    pub(crate) rest_targets: bool,
    /// Those that may be given back when idle, by their objects.
    resting: Mutex<Vec<(usize, Weak<Tex>)>>,
    /// Is told the objects whose textures were given back so.
    rested: OnceLock<Box<dyn Fn(usize) + Send + Sync>>,
    /// Is told the objects of textures just made.
    born: OnceLock<Box<dyn Fn(usize) + Send + Sync>>,
    /// Is told the bytes of the title's memory that were shown for a texture ([`InPlace::show`]) when it is given up.
    left: OnceLock<Box<dyn Fn(u64, u64) + Send + Sync>>,
    thrift: Thrift,
    /// Is told the objects of depth textures whose twins came or went.
    turned: OnceLock<Box<dyn Fn(usize) + Send + Sync>>,
    /// Twins nobody wrote any more, and the frame they went in: lists in flight may still have copies of views of them.
    idle: Mutex<VecDeque<(u64, Arc<Twins>)>>,
    held: Mutex<Vec<Held>>,
    /// Is told the numbers of textures that no view is to show any longer.
    outlived: OnceLock<Box<dyn Fn(&HashSet<u32>) -> usize + Send + Sync>>,
}

#[derive(Default)]
pub(crate) struct Counts {
    pub(crate) made: AtomicU64,
    pub(crate) again: AtomicU64,
    pub(crate) failed: AtomicU64,
    pub(crate) released: AtomicU64,
    /// Given back because they were idle, and their bytes.
    pub(crate) rested: AtomicU64,
    pub(crate) rested_bytes: AtomicU64,
    /// Reclaimed cold alias-pool targets, their bytes, rebirths, and recurring targets pinned after rebirth.
    pub(crate) cold_evicted: AtomicU64,
    pub(crate) cold_evicted_bytes: AtomicU64,
    pub(crate) cold_returned: AtomicU64,
    pub(crate) cold_pinned: AtomicU64,
    /// Targets that went with nothing left in them, their bytes, and how many came back; of those, never written: how many, and their bytes.
    pub(crate) dead: [AtomicU64; 3],
    pub(crate) unwritten: [AtomicU64; 2],
    /// The longest it took to look for them, in microseconds.
    dead_us: AtomicU64,
    /// Depth textures that got twins, those of them that got them again, and those that got none for want of memory.
    pub(crate) twins: AtomicU64,
    pub(crate) twins_again: AtomicU64,
    pub(crate) twins_refused: AtomicU64,
    /// Twins that went because nobody wrote them, and their bytes.
    pub(crate) twins_went: AtomicU64,
    pub(crate) twins_went_bytes: AtomicU64,
    /// Places that were made to show nothing, because what they showed was given up long ago ([`HELD`]).
    outlived: AtomicU64,
    /// Textures of the files' kind the game copied into.
    pub(crate) taken_over: AtomicU64,
    pub(crate) bytes: AtomicU64,
    /// Textures the title's processor reads in place; copies of rows for it, and their bytes.
    pub(crate) in_place: AtomicU64,
    pub(crate) rows: AtomicU64,
    pub(crate) row_bytes: AtomicU64,
    /// Copies put off to the next frame's end, because the card had memory of its own there.
    pub(crate) rows_later: AtomicU64,
    /// Copies left out, because nobody has the address, and their bytes.
    pub(crate) rows_left: AtomicU64,
    pub(crate) left_bytes: AtomicU64,
    /// The frame, and copies, bytes, copies left out and their bytes until then, when it was last told of them ([`Textures::line`]).
    said: Mutex<[u64; 5]>,
    /// Bytes given up so far.
    given_up: AtomicU64,
    /// Bytes made and given up until the frame before.
    before: [AtomicU64; 2],
}

impl Drop for Textures {
    fn drop(&mut self) {
        if let Some(drops) = self.drops.take() {
            // Close the only producer. The worker drains the bounded queue before the device goes.
            drop(drops.send);
            if drops.worker.join().is_err() {
                tracing::warn!("PC renderer: texture release worker panicked");
            }
        }
    }
}

impl Textures {
    /// # Safety
    /// The engine image and tracker globals stay mapped for the renderer's lifetime.
    /// Zero uses the fallback clear without accessing the engine.
    pub(super) unsafe fn with_trackers(device: &ID3D12Device, trackers: usize) -> Result<Textures, String> {
        let mut textures = Self::new(device)?;
        textures.trackers = super::dlss_inputs::says("LARP_PC_TEX_CLEAR_VALUE").then_some(trackers);
        Ok(textures)
    }

    pub(crate) fn new(device: &ID3D12Device) -> Result<Textures, String> {
        Self::with_async_drop(device, super::dlss_inputs::says("LARP_PC_TEX_ASYNC_DROP"))
    }

    fn with_async_drop(device: &ID3D12Device, async_drop: bool) -> Result<Textures, String> {
        let stand_in = STAND_INS.map(|(f, _)| {
            let mut s = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: DXGI_FORMAT(f as i32), ..Default::default() };
            let both = D3D12_FORMAT_SUPPORT1_RENDER_TARGET.0 | D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0;
            // SAFETY: a plain query into our own structure.
            let r = unsafe { device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut s).cast(), size_of_val(&s) as u32) };
            r.is_err() || s.Support1.0 & both != both
        });
        let on = super::dlss_inputs::says;
        let device: ID3D12Device10 = device.cast().map_err(err("the device is no ID3D12Device10"))?;
        let share_casts = on("LARP_PC_TEXTURES_CASTS");
        let copies = if on("LARP_PC_TEX_HITCH_OPT") { Copies::new(device.clone(), share_casts) } else { None };
        let spares = if spare::Spares::wanted() { spare::Spares::new(&device) } else { None };
        let pool = alias::Pool::new(&device);
        Ok(Textures {
            map_colour_frame: AtomicU64::new(u64::MAX),
            cards: Cards { stand_in, one_queue: false, device, share_casts, sizes: AllocationSizes::default(), copies, spares },
            opt2: on("LARP_PC_TEXTURES_OPT2"),
            trackers: None,
            live: LiveTable::new(on("LARP_PC_TEX_SHARD_OPT"), on("LARP_PC_TEXTURES_INDEX")),
            targets: RwLock::default(),
            address_of: RwLock::default(),
            copied: RwLock::default(),
            next: AtomicU32::new(1),
            wrote: Mutex::default(),
            late: Mutex::default(),
            told: AtomicU32::new(0),
            counts: Counts::default(),
            failed: Mutex::new(Vec::new()),
            gone: Mutex::new(VecDeque::new()),
            drops: if async_drop { TextureDrops::new() } else { None },
            retired_bytes: on("LARP_PC_TEXTURES_RETIRE").then(AtomicU64::default),
            waiting: AtomicU64::new(0),
            enough: AtomicU64::new(waiting_bytes(super::dlss_inputs::vram_trim())),
            room: OnceLock::new(),
            in_vain: Mutex::default(),
            frame: AtomicU64::new(0),
            play_frame: AtomicU64::new(1),
            in_play: AtomicBool::new(true),
            used_by_id: (0..USED_RING).map(|_| AtomicU64::new(0)).collect(),
            cold_meta: Mutex::default(),
            #[cfg(test)]
            test_alias_objects: Mutex::default(),
            dead: Dead::asked(),
            dead_meta: Mutex::default(),
            pool,
            sharing: Mutex::default(),
            #[cfg(test)]
            test_pages: Mutex::default(),
            rest_targets: asked_to_rest(std::env::var("LARP_PC_RENDER_IDLE_TARGETS").ok().as_deref()),
            resting: Mutex::default(),
            rested: OnceLock::new(),
            born: OnceLock::new(),
            left: OnceLock::new(),
            thrift: Thrift { lazy: on("LARP_PC_LAZY_DEPTH_TWINS"), evict: on("LARP_PC_IDLE_TEX_EVICT") },
            turned: OnceLock::new(),
            idle: Mutex::default(),
            held: Mutex::default(),
            outlived: OnceLock::new(),
        })
    }

    #[cfg(test)]
    pub(super) fn with_rest_targets(device: &ID3D12Device, rest_targets: bool) -> Result<Textures, String> {
        let mut textures = Self::with_async_drop(device, false)?;
        textures.rest_targets = rest_targets;
        Ok(textures)
    }

    /// Who is told the object of each texture that is made, on the thread that needed it. (Once.)
    pub(crate) fn on_birth(&self, tell: Box<dyn Fn(usize) + Send + Sync>) {
        let _ = self.born.set(tell);
    }

    /// Who is told the object of each texture that is given back because it was idle. (Once.)
    pub(crate) fn on_rest(&self, tell: Box<dyn Fn(usize) + Send + Sync>) {
        let _ = self.rested.set(tell);
    }

    /// Who is told the object of a depth texture when what shaders write in its place came or went, on the thread that did it. (Once.)
    pub(crate) fn on_twins(&self, tell: Box<dyn Fn(usize) + Send + Sync>) {
        let _ = self.turned.set(tell);
    }

    /// Who takes textures that were given up long ago out of the views, and says out of how many places. (Once.)
    pub(crate) fn on_outlived(&self, tell: Box<dyn Fn(&HashSet<u32>) -> usize + Send + Sync>) {
        let _ = self.outlived.set(tell);
    }

    /// Who is told of memory that was shown for a texture and needs to be no longer. (Once.)
    pub(crate) fn on_leaving(&self, tell: Box<dyn Fn(u64, u64) + Send + Sync>) {
        let _ = self.left.set(tell);
    }

    /// Who makes room before many are made ([`Self::make_room`]). (Once.)
    pub(crate) fn on_want_of_room(&self, make: Box<Room>) {
        let _ = self.room.set(make);
    }

    /// The card's effective format and flags.
    fn plan(&self, t: &Shape) -> (u32, u32) {
        let mut flags = t.flags;
        let mut format = pc_format(t.format);
        if flags & DEPTH != 0 {
            // A PC depth texture is never written by shaders.
            flags &= !UNORDERED;
            if let Some(&(_, typeless)) = DEPTH_FORMATS.iter().find(|&&(typed, _)| typed == format) {
                format = typeless;
            }
            return (format, flags);
        }
        if flags & (TARGET | UNORDERED) != 0
            && let Some(i) = STAND_INS.iter().position(|&(f, _)| f == format)
            && self.cards.stand_in[i]
        {
            format = STAND_INS[i].1;
        }
        // (An sRGB texture shaders write is made in its plain twin: the views say which is meant.)
        if flags & UNORDERED != 0 && let Some(&(_, plain)) = SRGB.iter().find(|&&(s, _)| s == format) {
            format = plain;
        }
        (format, flags)
    }

    fn initial_clear(&self, object: usize, flags: u32) -> Option<D3D12_CLEAR_VALUE_0> {
        let trackers = self.trackers?;
        if flags & (TARGET | DEPTH) == 0 {
            return None;
        }
        let value = if trackers != 0 && object != 0 && let tls @ 1.. = crate::engine::thread_block() {
            // SAFETY: with_trackers supplies this build's globals. The graphics context is
            // thread-local (present::FrameEnd::context). Copies may have no bound target.
            unsafe { tracked_clear(get::<usize>(tls + 0x12a8), trackers, object, flags & DEPTH != 0) }
        } else {
            None
        };
        // Zero colour, or reverse-Z depth zero and stencil zero.
        Some(value.unwrap_or_default())
    }

    #[cfg(test)]
    pub(crate) fn make(&self, title: Shape) -> Result<Tex, String> {
        self.make_with_clear(0, title, self.initial_clear(0, title.flags))
    }

    fn make_with_clear(&self, object: usize, title: Shape, value: Option<D3D12_CLEAR_VALUE_0>) -> Result<Tex, String> {
        let (format, flags) = self.plan(&title);
        let (mut casts, list) = if flags & DEPTH == 0 {
            cast_formats(format, flags & UNORDERED != 0, self.cards.share_casts, value.is_some())
        } else {
            (Cow::default(), Cow::default())
        };
        let desc = |format: u32, flags: u32| description(&title, format, flags);
        // (Not the twins of depth, which are neither.)
        let near = |flags: u32| self.cards.one_queue && flags & (TARGET | DEPTH) != 0;
        let clear = |format, flags, list: &[DXGI_FORMAT]| value.and_then(|v| clear_format(format, flags, list).map(|fmt| D3D12_CLEAR_VALUE { Format: fmt, Anonymous: v }));
        let layout = |flags: u32| if near(flags) { D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON } else { D3D12_BARRIER_LAYOUT_COMMON };
        let create = |format, flags, list: &[DXGI_FORMAT]| {
            committed(&self.cards.device, &desc(format, flags), layout(flags), list, clear(format, flags, list).as_ref(), false)
        };
        let copies = self.cards.copies.as_ref().filter(|_| flags == 0 && title.samples == 1);
        let original = desc(format, flags);
        let placed = self.place(object, &title, format, &original, layout(flags), &list, clear(format, flags, &list).as_ref());
        let spares = self.cards.spares.as_ref().filter(|_| placed.is_none() && flags & (TARGET | DEPTH | UNORDERED) != 0);
        let spares = spares.map(|s| (s, spare::Recipe::new(original, layout(flags), list.clone(), clear(format, flags, &list))));
        let ready = match (copies, &spares) {
            (Some(copies), _) => copies.take(&original).map(|ready| (ready.resource, ready.bytes)),
            (_, Some((spares, recipe))) => spares.take(recipe),
            _ => None,
        };
        let mut used = format;
        let mut prepared_bytes = None;
        let (mut shares, mut lies_with_another) = (None, false);
        let ready = match placed {
            Some((resource, its, with_another)) => {
                (shares, lies_with_another) = (Some(its), with_another);
                Some((resource, 0))
            }
            None => ready,
        };
        let mut made = match ready {
            Some((resource, bytes)) => {
                // The producer received the size of this exact description on
                // this device. Even a cache hit would take a read lock and hash it.
                prepared_bytes = (self.opt2 && shares.is_none()).then_some(bytes);
                Ok(Some(resource))
            }
            None => card::again(|| create(format, flags, &list), || self.give_back()),
        };
        // Never predict a cast list that was refused. The ordinary fallback below stays synchronous.
        let as_asked = matches!(made, Ok(Some(_)));
        let refill = copies.filter(|_| as_asked);
        if !matches!(made, Ok(Some(_))) && !casts.is_empty() {
            // Typeless shows as all of its family; only what other families read is lost.
            casts = Cow::Borrowed(&[]);
            used = family(format);
            made = create(used, flags, &[]);
        }
        let resource = match made {
            Ok(Some(r)) => r,
            Ok(None) => return Err(format!("{title:?}: nothing came back")),
            Err(e) => return Err(format!("{title:?} as format {used}: {e}")),
        };
        // (Of those that share memory the first counts it.)
        let own_bytes = if lies_with_another { 0 } else { prepared_bytes.unwrap_or_else(|| self.size(&title, used, flags)) };
        if let Some(copies) = refill {
            copies.request(original, own_bytes);
        }
        if flags & (TARGET | DEPTH) != 0 {
            keep_target(&self.cards.device, &resource, own_bytes);
        }
        // (What the engine makes while it starts is one of a kind, or all of the kind at once.)
        if let Some((spares, recipe)) = spares.filter(|_| as_asked && self.frame.load(Relaxed) >= REST_START) {
            spares.ask(recipe, own_bytes);
        }
        let planes = if matches!(used, 19 | 44) { 2 } else { 1 };
        // (24-bit depth is copied to and from nothing else; the console has none.)
        let mut beside = None;
        if title.flags & (DEPTH | UNORDERED) == DEPTH | UNORDERED && matches!(used, 19 | 39 | 53) && title.samples == 1 {
            let mut b = Box::<Beside>::default();
            if !self.thrift.lazy {
                let twins = self.make_twins(&title, used, planes)?;
                self.counts.bytes.fetch_add(twins.bytes, Relaxed);
                self.counts.twins.fetch_add(1, Relaxed);
                b.used = AtomicU64::new(self.frame.load(Relaxed));
                b.ready = AtomicBool::new(true);
                b.twins = RwLock::new(Some(Arc::new(twins)));
            }
            beside = Some(b);
        }
        let mips = if super::files::stream_opt() && title.mips as u16 != 0 {
            u32::from(title.mips as u16)
        } else {
            // SAFETY: the live resource knows how many levels D3D chose when the title requested all of them.
            unsafe { resource.GetDesc() }.MipLevels.into()
        };
        self.counts.bytes.fetch_add(own_bytes, Relaxed);
        let id = self.next.fetch_add(1, Relaxed);
        super::listing::made(id, title.width, title.height, format);
        let tex = Tex {
            map_layout: None,
            resource,
            near: near(flags),
            id,
            title: Shape { mips, ..title },
            format: used,
            casts,
            flags,
            planes,
            beside,
            lamps: OnceLock::new(),
            own_bytes,
            in_place: None,
            laid: 0,
            address: 0,
            in_alias_pool: false,
            presented: AtomicBool::new(false),
            rests: false,
            used: AtomicU64::new(0),
            play_used: AtomicU64::new(self.play_frame.load(Relaxed)),
            let_go: AtomicBool::new(false),
            watch: alias::Watch::default(),
            shares,
            lies_at: OnceLock::new(),
            pages: Mutex::default(),
        };
        self.name(&tex, std::iter::once(&tex.resource));
        if let Some(twins) = tex.twins() {
            self.name(&tex, twins.all());
        }
        Ok(tex)
    }

    /// `one`: everything that uses these textures runs on the graphics queue. Targets and depth then rest in its own layout ([`Tex::near`]): on an
    /// RX 6600 it takes 1 to 4 us to put one of 2560x1440 there and take it back, and 47 to 51 us by way of `COMMON` (`barriers_cost.rs`).
    pub(crate) fn on_one_queue(mut self, one: bool) -> Textures {
        self.cards.one_queue = one;
        self
    }

    /// Names resources of a texture, for whoever looks for what was lost with the card.
    fn name<'a>(&self, t: &Tex, all: impl Iterator<Item = &'a ID3D12Resource>) {
        if super::crash::watched() {
            let name = HSTRING::from(format!("picture {}, {}x{}x{} format {}", t.id, t.title.width, t.title.height, t.title.depth, t.format));
            for r in all {
                // SAFETY: a texture just made; the name is copied.
                let _ = unsafe { r.SetName(&name) };
            }
        }
    }

    /// Memory was refused: what is only kept for the next one goes.
    fn give_back(&self) {
        if let Some(copies) = &self.cards.copies {
            copies.release();
        }
        if let Some(spares) = &self.cards.spares {
            spares.release();
        }
        if let Some(drops) = &self.drops {
            drops.drain();
        }
        super::files_card::empties();
    }

    /// The bytes a texture takes on the card.
    fn size(&self, title: &Shape, format: u32, flags: u32) -> u64 {
        let began = Instant::now();
        let info = self.cards.sizes.of(&self.cards.device, &description(title, format, flags));
        let took = began.elapsed();
        if took >= LONG {
            tracing::info!("PC renderer: allocation size lookup took {:.1} ms for {title:?}", took.as_secs_f64() * 1000.0);
        }
        info.SizeInBytes
    }

    /// What shaders write in place of the `planes` planes of a depth texture that was made in the typeless `format`.
    fn make_twins(&self, title: &Shape, format: u32, planes: u32) -> Result<Twins, String> {
        let mut twins = Twins { planes: [None, None], bytes: 0 };
        for (plane, twin) in twins.planes.iter_mut().enumerate().take(planes as usize) {
            let format = family(twin_format(format, plane as u32));
            let desc = description(title, format, UNORDERED);
            // (Not zeroed: each part is copied from the depth texture, or written all over, before it is read: `layouts.rs`.)
            let create = || committed_in(&self.cards.device, D3D12_HEAP_FLAG_CREATE_NOT_ZEROED, &desc, D3D12_BARRIER_LAYOUT_COMMON, &[], None, false);
            let made = card::again(create, || self.give_back());
            *twin = Some(made.map_err(|e| e.to_string()).and_then(|r| r.ok_or("nothing came back".into())).map_err(|e| format!("{title:?}, the one shaders write: {e}"))?);
            twins.bytes += self.size(title, format, UNORDERED);
        }
        Ok(twins)
    }

    /// What the lamps' ray-traced shadows remember behind their atlas `t`, made when they first write it. None: it was not to be had, or the engine gave
    /// the texture up. (A frame without it is only noisier.)
    pub(super) fn lamp_history<'a>(&self, t: &'a Tex) -> Option<&'a ID3D12Resource> {
        if t.lamps.get().is_none() {
            self.remember(t);
        }
        t.lamp_history()
    }

    #[cold]
    fn remember(&self, t: &Tex) {
        /// An atlas is a few MiB. What is so much larger is none.
        const MOST: u64 = 64 << 20;
        let format = DXGI_FORMAT_R32_UINT.0 as u32;
        let title = Shape { mips: 1, ..t.title };
        let bytes = self.size(&title, format, UNORDERED);
        let history = if bytes > MOST { None } else { self.make_history(&title, format).map(|resource| LampHistory { resource, bytes }) };
        self.live.attach_lamps(t, history, |h| {
            self.name(t, std::iter::once(&h.resource));
            self.counts.bytes.fetch_add(h.bytes, Relaxed);
        });
    }

    /// (Fresh from the system it is all noughts, which is no frame's.)
    fn make_history(&self, title: &Shape, format: u32) -> Option<ID3D12Resource> {
        let desc = description(title, format, UNORDERED);
        let make = || {
            let mut resource = None;
            // SAFETY: the description lives through creation.
            unsafe {
                self.cards.device.CreateCommittedResource3(
                    &D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
                    D3D12_HEAP_FLAG_NONE,
                    &desc,
                    D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
                    None,
                    None,
                    None,
                    &mut resource,
                )
            }
            .map(|()| resource)
        };
        match card::again(make, || self.give_back()) {
            Ok(resource) => resource,
            Err(why) => {
                self.failure(format!("{title:?}, what the lamps' shadows remember: {why}"));
                None
            }
        }
    }

    /// Shaders are to write `t`, the texture of `object`, from here on: what they write in place of a depth texture is made now if it is not there, and
    /// the views of it are written, before anybody says a word about it to the card. `false`: they cannot write it.
    #[inline]
    pub(crate) fn to_write(&self, object: usize, t: &Arc<Tex>) -> bool {
        self.used(t);
        let Some(b) = &t.beside else { return t.flags & UNORDERED != 0 };
        // (In this order: [`Self::evict`] looks at the two the other way round, so one of us sees the other.)
        b.used.store(self.frame.load(Relaxed), SeqCst);
        b.ready.load(SeqCst) || self.twin(object, t, b)
    }

    #[cold]
    fn twin(&self, object: usize, t: &Arc<Tex>, b: &Beside) -> bool {
        // (Whoever comes second waits until the views are written: its work may go by them.)
        let _making = b.making.lock().unwrap_or_else(|e| e.into_inner());
        if b.ready.load(SeqCst) {
            return true;
        }
        let refused = b.refused.load(Relaxed);
        if refused != 0 && self.frame.load(Relaxed) + 1 < refused + REFUSED {
            return false;
        }
        let began = Instant::now();
        let made = self.make_twins(&t.title, t.format, t.planes);
        let took = began.elapsed();
        slow::spent(On::Targets, took);
        if took >= LONG {
            tracing::info!("PC renderer: {:.1} ms to make what shaders write in place of a depth texture: {:?}", took.as_secs_f64() * 1000.0, t.title);
        }
        let twins = match made {
            Ok(twins) => Arc::new(twins),
            Err(why) => {
                b.refused.store(self.frame.load(Relaxed) + 1, Relaxed);
                self.counts.twins_refused.fetch_add(1, Relaxed);
                self.failure(why);
                return false;
            }
        };
        self.name(t, twins.all());
        self.counts.bytes.fetch_add(twins.bytes, Relaxed);
        {
            let by_object = self.live.shard(object).write().unwrap_or_else(|e| e.into_inner());
            if by_object.get(&object).is_none_or(|l| l.id != t.id) {
                // (The engine gave the texture up meanwhile. Nobody has seen these.)
                self.counts.given_up.fetch_add(twins.bytes, Relaxed);
                return false;
            }
            self.live.add_bytes(twins.bytes);
            *b.twins.write().unwrap_or_else(|e| e.into_inner()) = Some(twins);
        }
        b.refused.store(0, Relaxed);
        self.counts.twins.fetch_add(1, Relaxed);
        self.counts.twins_again.fetch_add((b.went.load(Relaxed) != 0).into(), Relaxed);
        if let Some(tell) = self.turned.get() {
            tell(object);
        }
        b.ready.store(true, SeqCst);
        true
    }

    /// The twins of `t`, the texture of `object`, go, if nobody wrote them for long and nobody holds them. The bytes that were given back.
    ///
    /// The depth texture has the texels: it got them back at the end of the last list that wrote the twins. Lists on their way may have copies of views
    /// of them, so they wait for their frames as a texture does that was given up. Only [`Self::frame`] calls this: no slot is looked at between the
    /// moment they are gone and the one at which the views know ([`super::views::Views::frame`] is on the same thread).
    fn evict(&self, object: usize, t: &Arc<Tex>) -> Option<u64> {
        let b = t.beside.as_ref()?;
        let _making = b.making.try_lock().ok()?;
        let now = self.frame.load(Relaxed);
        let twins = {
            let by_object = self.live.shard(object).write().unwrap_or_else(|e| e.into_inner());
            by_object.get(&object).filter(|l| l.id == t.id)?;
            let mut twins = b.twins.write().unwrap_or_else(|e| e.into_inner());
            // (A recorder that named them in a barrier holds them, and gets no others before it is through.)
            twins.as_ref().filter(|t| Arc::strong_count(t) == 1)?;
            b.ready.store(false, SeqCst);
            if !b.is_idle(now) {
                b.ready.store(true, SeqCst);
                return None;
            }
            let twins = twins.take()?;
            self.live.sub_bytes(twins.bytes);
            twins
        };
        if let Some(tell) = self.turned.get() {
            tell(object);
        }
        b.went.fetch_add(1, Relaxed);
        let bytes = twins.bytes;
        let c = &self.counts;
        [&c.twins_went, &c.twins_went_bytes, &c.given_up].into_iter().zip([1, bytes, bytes]).for_each(|(n, by)| _ = n.fetch_add(by, Relaxed));
        self.idle.lock().unwrap_or_else(|e| e.into_inner()).push_back((now, twins));
        Some(bytes)
    }

    /// The card's memory is short: twins nobody wrote for long go, those first that wait longest, and textures that were given up long ago are taken out
    /// of the views that still show them.
    ///
    /// Nothing else goes. That no list wrote a texture for long does not say that none reads it: programs find it by the number of its place in the
    /// heap, and nobody is told. And the engine draws many things once and keeps them, so one that came back empty would stay empty.
    ///
    /// Twins go for `shortfall` bytes at the most, and [`AT_ONCE`] at a time (the last one may go beyond either). The bytes that went.
    fn trim(&self, now: u64, pressure: Pressure, shortfall: u64) -> u64 {
        if !self.thrift.evict || !now.is_multiple_of(LOOKS) {
            return 0;
        }
        let tight = pressure == Pressure::Tight;
        let mut outlived = HashSet::new();
        self.held.lock().unwrap_or_else(|e| e.into_inner()).retain_mut(|h| {
            if tight && !h.told && h.frame + HELD <= now {
                h.told = true;
                outlived.insert(h.id);
            }
            h.tex.strong_count() != 0
        });
        if !outlived.is_empty() && let Some(tell) = self.outlived.get() {
            self.counts.outlived.fetch_add(tell(&outlived) as u64, Relaxed);
        }
        if !tight || shortfall == 0 {
            return 0;
        }
        let most = shortfall.min(AT_ONCE);
        let mut idle: Vec<(u64, usize, Arc<Tex>)> = Vec::new();
        for shard in &self.live.shards {
            let by_object = shard.0.read().unwrap_or_else(|e| e.into_inner());
            let of = |(&object, t): (&usize, &Arc<Tex>)| {
                let b = t.beside.as_ref().filter(|b| b.ready.load(Relaxed) && b.is_idle(now))?;
                Some((b.used.load(Relaxed), object, t.clone()))
            };
            idle.extend(by_object.iter().filter_map(of));
        }
        idle.sort_unstable_by_key(|&(used, object, _)| (used, object));
        let (mut count, mut bytes) = (0, 0);
        for (_, object, t) in idle {
            if bytes >= most {
                break;
            }
            if let Some(went) = self.evict(object, &t) {
                (count, bytes) = (count + 1, bytes + went);
            }
        }
        if count != 0 {
            tracing::info!("PC renderer: the card's memory is short: what shaders write in place of {count} depth textures goes, {} MiB nobody wrote for long", bytes >> 20);
        }
        bytes
    }

    /// How much has to leave the card for it to be back where [`super::pressure::reclaim_goal`] wants it.
    fn shortfall_now(&self) -> u64 {
        let dedicated = card::get().map_or(0, |c| c.memory);
        let [used, room] = {
            let seen = card::seen();
            if seen[1] != 0 { seen } else { card::memory_used().unwrap_or([0, 0]) }
        };
        if room == 0 {
            // Nothing is known but that it is short: a little at a time.
            return super::pressure::CUSHION;
        }
        // Down to where it no longer counts as short, the way back included ([`card::trim_short`]).
        let short = card::short().then(|| {
            let back = if limit::tuned(room) || card::adaptive_trim() { 256 << 20 } else { 0 };
            limit::margin(room, card::fg_reserve()) + back
        });
        let goal = super::pressure::reclaim_goal(room, dedicated, card::governor::cache_target(), short);
        super::pressure::shortfall(used, super::strayed::known(), goal)
    }

    fn failure(&self, why: String) {
        let mut f = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        if f.len() < 16 && !f.contains(&why) {
            tracing::warn!(why, "PC renderer: a texture could not be made");
            f.push(why);
        }
    }

    /// With switches of a test's own, whatever the environment says.
    #[cfg(test)]
    pub(crate) fn thrifty(device: &ID3D12Device, lazy: bool, evict: bool) -> Result<Textures, String> {
        let mut all = Self::new(device)?;
        all.thrift = Thrift { lazy, evict };
        Ok(all)
    }

    /// At least so many frames later the card's memory is short.
    #[cfg(test)]
    pub(crate) fn starve(&self, frames: u64) {
        let now = (self.frame.load(Relaxed) + frames).next_multiple_of(LOOKS);
        self.frame.store(now, Relaxed);
        self.trim(now, Pressure::Tight, u64::MAX);
    }

    /// Twins for a texture no object has.
    #[cfg(test)]
    pub(crate) fn give_twins(&self, t: &Tex) {
        if let Some(b) = &t.beside && b.twins().is_none() {
            *b.twins.write().unwrap() = Some(Arc::new(self.make_twins(&t.title, t.format, t.planes).unwrap()));
            b.ready.store(true, SeqCst);
        }
    }

    /// Whether the title's processor reads the texture in place, and where: the title lays those out in plain rows (which begin on 256 bytes, as a
    /// copy's into a buffer do), and nothing else that the card writes.
    fn in_place(&self, t: &Tex, object: usize, words: &[u32; 14]) -> Option<InPlace> {
        /// `D3D12_TEXTURE_LAYOUT_ROW_MAJOR`, and the console's own word for it.
        const PLAIN: [u32; 2] = [1, 0x100];
        if !PLAIN.contains(&words[11]) || t.title.mips != 1 || t.title.depth > 1 || t.title.samples != 1
            || t.depth() || family(t.format) != family(pc_format(t.title.format))
        {
            return None;
        }
        let Some(What::Texture { address, .. }) = resources::what(object) else { return None };
        if address == 0 || super::files::is_handle(address) || super::files::word(address).is_none() {
            return None;
        }
        let (mut at, mut rows) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
        // SAFETY: plain questions about a live texture.
        unsafe { self.cards.device.GetCopyableFootprints(&t.resource.GetDesc(), 0, 1, 0, Some(&mut at), Some(&mut rows), None, None) };
        let bytes = u64::from(at.Footprint.RowPitch) * u64::from(rows);
        Some(InPlace {
            rows: Rows { address, bytes, footprint: at.Footprint },
            name: Name::of(object),
            copies: AtomicU32::new(0),
            left: AtomicU32::new(0),
            of_compute: AtomicU32::new(0),
            owed: AtomicU8::new(0),
            stage: AtomicU8::new(InPlace::NOT_YET),
            waited: AtomicU8::new(0),
            last: AtomicU64::new(0),
            often: AtomicBool::new(false),
        })
    }

    /// The texture of the title's object at `object`, if something was done with it already. (One of another object that had the address
    /// before goes.)
    pub(crate) fn fitting(&self, object: usize, words: &[u32; 14]) -> Option<Arc<Tex>> {
        // (Writing a view of it is no use of it.)
        let t = self.live.shard(object).read().unwrap_or_else(|e| e.into_inner()).get(&object).cloned()?;
        self.check_fit(object, words, t)
    }

    /// A view that already looked up this object can check the very same Arc.
    pub(super) fn check_fit(&self, object: usize, words: &[u32; 14], t: Arc<Tex>) -> Option<Arc<Tex>> {
        if t.fits(&Shape::of(words)) {
            return Some(t);
        }
        self.counts.again.fetch_add(1, Relaxed);
        self.released(object, t.id);
        None
    }

    /// The same for whoever draws, computes or copies into it: made now if it is not there.
    ///
    /// It is made outside the lock: that takes 0.05 to 0.5 ms, and every draw of every other list looks textures up meanwhile. When two lists want
    /// the same one at the same time, the one that is there first stays.
    #[inline]
    pub(crate) fn of(&self, object: usize, words: &[u32; 14]) -> Option<Arc<Tex>> {
        let shape = Shape::of(words);
        {
            let by_object = self.live.shard(object).read().unwrap_or_else(|e| e.into_inner());
            if let Some(t) = by_object.get(&object).filter(|t| t.fits(&shape)) {
                // (Marked under the lock, so that [`Self::rest`] sees it.)
                self.used(t);
                return Some(t.clone());
            }
        }
        self.create(object, words, shape)
    }

    #[cold]
    fn create(&self, object: usize, words: &[u32; 14], shape: Shape) -> Option<Arc<Tex>> {
        let layout = super::map_resolution::current().filter(|l| l.accepts(shape, words[11], self.frame.load(Relaxed), &self.map_colour_frame));
        let physical = layout.map_or(shape, |l| l.physical(shape));
        let began = Instant::now();
        let made = self.make_with_clear(object, physical, self.initial_clear(object, shape.flags));
        let took = began.elapsed();
        slow::spent(On::Targets, took);
        if took >= LONG {
            tracing::info!("PC renderer: {:.1} ms to make a texture of the engine's: {shape:?}", took.as_secs_f64() * 1000.0);
        }
        match made {
            Ok(mut t) => {
                t.map_layout = layout;
                if layout.is_some() {
                    tracing::info!("pause map: target {} {}x{} format {} bytes {}", t.id, t.title.width, t.title.height, t.format, t.own_bytes);
                }
                (t.laid, t.in_place) = (words[11], self.in_place(&t, object, words));
                let address = self.address_of.read().unwrap_or_else(|e| e.into_inner()).get(&object).copied().unwrap_or(0);
                let in_pool = (address != 0 && !super::files::is_handle(address) && crate::system::memory::in_pool(address)) || {
                    #[cfg(test)]
                    {
                        self.test_alias_objects.lock().unwrap_or_else(|e| e.into_inner()).contains(&object)
                    }
                    #[cfg(not(test))]
                    {
                        false
                    }
                };
                t.address = address;
                t.in_alias_pool = in_pool;
                let now = self.frame.load(Relaxed);
                let now_play = self.play_frame.load(Relaxed);
                let idle_4k = self.rest_targets && may_rest(&t.requested(), t.in_place.is_some(), now);
                let cold_eligible = in_pool && t.in_place.is_none() && t.own_bytes >= COLD_MIN_BYTES && cold_mode() != ColdMode::Off;
                // (The views keep books of those alone that may go while their objects stay.)
                let may_go = (self.dead.any() || alias::enabled()) && t.title.drawn() && t.in_place.is_none();
                t.rests = idle_4k || cold_eligible || may_go;
                t.used = AtomicU64::new(now);
                t.play_used = AtomicU64::new(now_play);
                let t = Arc::new(t);
                #[cfg(test)]
                tests::MEANWHILE.take().into_iter().for_each(|f| f());
                let published = self.live.publish(object, &t, self.opt2);
                let before = match published {
                    Published::Already(first) => {
                        // (Nobody has seen this one.)
                        self.used(&first);
                        self.counts.given_up.fetch_add(t.bytes(), Relaxed);
                        return Some(first);
                    }
                    Published::New { replaced } => replaced,
                };
                if crate::journal::made(object, t.id, t.bytes(), took) {
                    super::lives::back(now);
                }
                if cold_eligible {
                    let mut all_meta = self.cold_meta.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(meta) = all_meta.get_mut(&object)
                        && meta.evicted
                    {
                        meta.evicted = false;
                        // (The map and the menus ask for theirs each time they open. That is no churn in play, so it pins nothing.)
                        if self.in_play.load(Relaxed) {
                            meta.counted = Some((now, meta.returns, meta.soon_returns, meta.pinned));
                            meta.returns = meta.returns.saturating_add(1);
                            let base = cold_base_rest(meta.tight_card, Pressure::Normal);
                            if now_play.saturating_sub(meta.evicted_at) < base.saturating_mul(2) {
                                meta.soon_returns = meta.soon_returns.saturating_add(1);
                            }
                        }
                        let should_pin = meta.soon_returns >= 1 || meta.returns >= 2;
                        if should_pin && !meta.pinned {
                            meta.pinned = true;
                            self.counts.cold_pinned.fetch_add(1, Relaxed);
                        }
                        self.counts.cold_returned.fetch_add(1, Relaxed);
                    }
                }
                if may_go && let Some((gone, returns)) = self.dead_meta.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&object)
                    && std::mem::take(gone)
                {
                    *returns = returns.saturating_add(1);
                    self.counts.dead[2].fetch_add(1, Relaxed);
                }
                if t.shares.is_some() {
                    self.sharing.lock().unwrap_or_else(|e| e.into_inner()).0.push((object, Arc::downgrade(&t)));
                }
                self.counts.made.fetch_add(1, Relaxed);
                self.counts.in_place.fetch_add(t.in_place.is_some().into(), Relaxed);
                if let Some(before) = before {
                    self.counts.again.fetch_add(1, Relaxed);
                    self.retire(before);
                }
                if idle_4k {
                    self.resting.lock().unwrap_or_else(|e| e.into_inner()).push((object, Arc::downgrade(&t)));
                }
                if let Some(tell) = self.born.get() {
                    tell(object);
                }
                Some(t)
            }
            Err(why) => {
                self.counts.failed.fetch_add(1, Relaxed);
                self.failure(why);
                None
            }
        }
    }

    /// The engine made an object for a texture the card writes, whose memory begins at `address`.
    pub(crate) fn made_at(&self, address: u64, object: usize) {
        if address != 0 {
            self.targets.write().unwrap_or_else(|e| e.into_inner()).insert(address, object);
            self.address_of.write().unwrap_or_else(|e| e.into_inner()).insert(object, address);
        }
    }
    /// The last one it made there, for a view that names it by the address.
    pub(crate) fn target_at(&self, address: u64) -> Option<usize> {
        if self.opt2 && address == 0 {
            return None;
        }
        self.targets.read().unwrap_or_else(|e| e.into_inner()).get(&address).copied()
    }

    /// The engine gave up an object, whose memory is at `address`: its texture goes when the last list and view that hold it are done, and no view
    /// finds it by the address.
    pub(crate) fn let_go(&self, object: usize, address: u64) {
        // Neither address book admits zero. Other objects may have reused a
        // nonzero address between the shared lookup and taking the write lock.
        if address != 0 || !self.opt2 {
            self.forget_address(object, address);
        }
        if let Some(id) = self.id_of(object) {
            self.released(object, id);
        }
        self.address_of.write().unwrap_or_else(|e| e.into_inner()).remove(&object);
        self.cold_meta.lock().unwrap_or_else(|e| e.into_inner()).remove(&object);
        if self.dead.any() {
            self.dead_meta.lock().unwrap_or_else(|e| e.into_inner()).remove(&object);
        }
        self.pool.forget(object);
    }

    fn forget_address(&self, object: usize, address: u64) {
        for book in [&self.targets, &self.copied] {
            // (Most stand in neither.)
            let its = |all: &Map<u64, usize>| all.get(&address) == Some(&object);
            if its(&book.read().unwrap_or_else(|e| e.into_inner())) {
                let mut all = book.write().unwrap_or_else(|e| e.into_inner());
                if self.opt2 {
                    if let Entry::Occupied(e) = all.entry(address) && *e.get() == object {
                        e.remove();
                    }
                } else if its(&all) {
                    all.remove(&address);
                }
            }
        }
    }

    /// Texture `id` is an object's no longer: it goes as said above. (The object may have another by now.)
    fn released(&self, object: usize, id: u32) {
        let removed = self.live.remove(object, id, self.opt2);
        if let Some(t) = removed {
            self.counts.released.fetch_add(1, Relaxed);
            self.retire(t);
        }
    }

    /// A list wrote these, which the title's processor reads in place.
    pub(crate) fn wrote(&self, these: Vec<Arc<Tex>>) {
        if !these.is_empty() {
            let mut all = self.wrote.lock().unwrap_or_else(|e| e.into_inner());
            self.merge_written(&mut all, these);
        }
    }

    fn merge_written(&self, all: &mut Vec<Arc<Tex>>, these: Vec<Arc<Tex>>) {
        // written() hands off the allocation every frame. The first list's
        // tracker normally supplies distinct IDs, so keep its allocation.
        if self.opt2 && all.is_empty() && !these.is_empty()
            && these.iter().enumerate().all(|(i, t)| !these[..i].iter().any(|o| o.id == t.id))
        {
            *all = these;
            return;
        }
        for t in these {
            // The last write goes last: two textures may lie in the same memory.
            if self.opt2 {
                if let Some(i) = all.iter().position(|o| o.id == t.id) {
                    all.remove(i);
                }
            } else {
                all.retain(|o| o.id != t.id);
            }
            all.push(t);
        }
    }

    pub(crate) fn has_written(&self) -> bool {
        !self.wrote.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    /// All of those since the last time it was asked.
    pub(crate) fn written(&self) -> Vec<Arc<Tex>> {
        std::mem::take(&mut *self.wrote.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The rows of one of them are on their way to the title's memory, in a list for `queue`.
    pub(super) fn brought(&self, t: &Tex, queue: u8) {
        let Some(p) = &t.in_place else { return };
        if queue == COMPUTE {
            p.of_compute.fetch_add(1, Relaxed);
        }
        if p.copies.fetch_add(1, Relaxed) == 0 {
            self.tell(t, "the first copy", p);
        }
    }

    /// One that `queue` wrote stays where it is, because nobody has the address of the title's memory for it.
    pub(super) fn left_out(&self, t: &Arc<Tex>, queue: u8) {
        let Some(p) = &t.in_place else { return };
        // (If somebody asks at this moment, either he finds this or it is found below that he did.)
        p.owed.store(queue, SeqCst);
        if p.asked() {
            return self.owed(t, p);
        }
        self.counts.rows_left.fetch_add(1, Relaxed);
        self.counts.left_bytes.fetch_add(p.rows.bytes, Relaxed);
        if p.left.fetch_add(1, Relaxed) == 0 {
            self.tell(t, "left out from now on", p);
        }
    }

    /// The title has the address of the texture at `object` from now on ([`Way`]). What was left out before goes there at the next frame's end.
    pub(crate) fn asked(&self, object: usize) {
        if let Some(t) = self.get(object)
            && let Some(p) = &t.in_place
        {
            if p.left.load(Relaxed) != 0 {
                self.tell(&t, "copied again", p);
            }
            self.owed(&t, p);
        }
    }

    /// What was brought of it last may be overtaken by what was brought before: unless it is written again, it goes there once more, when all of
    /// this frame is through.
    pub(super) fn once_more(&self, t: &Arc<Tex>) {
        if let Some(p) = &t.in_place {
            self.late.lock().unwrap_or_else(|e| e.into_inner()).push((t.clone(), false, p.of_compute.load(Relaxed)));
        }
    }

    fn owed(&self, t: &Arc<Tex>, p: &InPlace) {
        match p.owed.swap(0, SeqCst) {
            0 => {}
            // (A list of that queue may write it at the frame's end, and the copy is on the other one: see `Recorder::put_in_place`.)
            COMPUTE => self.late.lock().unwrap_or_else(|e| e.into_inner()).push((t.clone(), false, p.of_compute.load(Relaxed))),
            _ => self.wrote(vec![t.clone()]),
        }
    }

    /// The frame's end: which of those that were written since the last one are copied now. The others are left out.
    pub(crate) fn choose(&self) {
        let mut due = Vec::new();
        self.late.lock().unwrap_or_else(|e| e.into_inner()).retain_mut(|(t, ended, of_compute)| {
            // (One that the compute queue wrote again since, with a list that knew of it, is there; one that was given up is nobody's. A copy on the
            // graphics queue says nothing: it may have come before what the compute queue wrote.)
            let still = t.in_place.as_ref().is_some_and(|p| !p.given_up() && p.of_compute.load(Relaxed) == *of_compute);
            if still && *ended {
                due.push(t.clone());
            }
            still && !std::mem::replace(ended, true)
        });
        let mut left = Vec::new();
        if self.opt2 {
            // Merge and partition under one lock. Move the old references out
            // before left_out, which can itself enqueue a new write.
            let mut all = self.wrote.lock().unwrap_or_else(|e| e.into_inner());
            self.merge_written(&mut all, due);
            left.extend(all.extract_if(.., |t| !t.in_place.as_ref().is_some_and(InPlace::wanted)));
        } else {
            self.wrote(due);
            self.wrote.lock().unwrap_or_else(|e| e.into_inner()).retain(|t| {
                let wanted = t.in_place.as_ref().is_some_and(InPlace::wanted);
                if !wanted {
                    left.push(t.clone());
                }
                wanted
            });
        }
        left.iter().for_each(|t| self.left_out(t, GRAPHICS));
    }

    fn tell(&self, t: &Tex, what: &str, p: &InPlace) {
        if self.told.fetch_add(1, Relaxed) < TOLD {
            tracing::info!(
                "PC renderer: rows for the title's processor: {what} of tex{} {}x{} format {}, {} KiB at {:#x} ({} copied, {} left out): {}",
                t.id, t.title.width, t.title.height, t.title.format, p.rows.bytes >> 10, p.rows.address, p.copies.load(Relaxed), p.left.load(Relaxed), p.way()
            );
        }
    }

    fn retire(&self, t: Arc<Tex>) {
        t.let_go.store(true, Relaxed);
        if let Some(p) = &t.in_place {
            // (Nobody reads it there any more, and by the frame's end the memory may be somebody else's.)
            self.wrote.lock().unwrap_or_else(|e| e.into_inner()).retain(|o| o.id != t.id);
            if p.give_up()
                && let Some(tell) = self.left.get()
            {
                tell(p.rows.address, p.rows.bytes);
            }
        }
        // (It is out of the books: its twins neither come nor go any more.)
        let bytes = t.bytes();
        self.counts.given_up.fetch_add(bytes, Relaxed);
        let mut gone = self.gone.lock().unwrap_or_else(|e| e.into_inner());
        self.waiting.fetch_add(bytes, Relaxed);
        if let Some(retired) = &self.retired_bytes {
            retired.fetch_add(bytes, Relaxed);
        }
        gone.push_back(Gone { frame: self.frame.load(Relaxed), held: false, tex: t });
    }

    /// How many bytes were given up and are not gone yet.
    pub(crate) fn given_up(&self) -> u64 {
        if let Some(retired) = &self.retired_bytes {
            return retired.load(Relaxed);
        }
        self.gone.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|g| g.tex.bytes()).sum()
    }

    /// The engine is about to make a texture the card writes. If much was given up and waits for its frames to pass, that goes first: when a setting
    /// wants other pictures it gives up 2 GB and makes as much in one frame, more than a card has beside the rest; and whoever goes through such a
    /// setting's values in a menu would have one set more with each of them, until there is no memory at all.
    ///
    /// The engine puts the new ones into the memory of the old, so at this moment nobody uses them any more, neither the card nor who records for it.
    /// (Later, when lists are begun again, there is no such moment: they may look at places that still show an old one.)
    pub(crate) fn make_room(&self) {
        if self.waiting.load(Relaxed) == 0 {
            return;
        }
        let enough = waiting_limit(self.enough.load(Relaxed), limit::pressure(), limit::trims().targets);
        self.make_room_at(enough);
    }

    /// Renderer installs Submission::still here. It requires every begun list to be through and excludes new recordings
    /// while the views are detached. Submission::through on a retirement timestamp alone would not protect later view lookups.
    fn make_room_at(&self, enough: u64) {
        let much = || self.waiting.load(Relaxed) >= enough;
        if !much() {
            return;
        }
        let Some(room) = self.room.get() else { return };
        let mut in_vain = self.in_vain.lock().unwrap_or_else(|e| e.into_inner());
        let frame = Some(self.frame.load(Relaxed));
        // (Another thread may have made room meanwhile, or waited in vain.)
        if !much() || *in_vain == frame {
            return;
        }
        let these: HashSet<u32> = self.gone.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|g| g.tex.id).collect();
        let began = Instant::now();
        let still = room(&these);
        let after = began.elapsed().as_secs_f32() * 1e3;
        if let Err([unsent, sent]) = still {
            *in_vain = frame;
            tracing::warn!(
                "PC renderer: pictures anew: {} given up wait for their frames: {unsent} lists were not sent, the card had {sent}, after {after:.1} ms",
                these.len()
            );
            return;
        }
        let (mut went, mut held, mut bytes) = (Vec::new(), 0, 0);
        {
            let mut gone = self.gone.lock().unwrap_or_else(|e| e.into_inner());
            let mut keep = |mut g: Gone| {
                // The callback ran without this lock. New arrivals were not covered by the all-lists check.
                if !these.contains(&g.tex.id) {
                    return Some(g);
                }
                // Who still has one may begin a list with it: that waits as before. (Nobody comes to have one any more.)
                if !g.held {
                    self.waiting.fetch_sub(g.tex.bytes(), Relaxed);
                }
                if Arc::strong_count(&g.tex) == 1 {
                    bytes += g.tex.bytes();
                    went.push(g.tex);
                    None
                } else {
                    if !g.held {
                        held += g.tex.bytes();
                        g.held = true;
                    }
                    Some(g)
                }
            };
            if let Some(retired) = &self.retired_bytes {
                // Keep the deque allocation and FIFO order. Only the original prefix is examined.
                for _ in 0..gone.len() {
                    let Some(g) = gone.pop_front() else {
                        tracing::warn!("PC renderer: fewer textures given up than were counted");
                        break;
                    };
                    if let Some(g) = keep(g) {
                        gone.push_back(g);
                    }
                }
                retired.fetch_sub(bytes, Relaxed);
            } else {
                let previous = std::mem::take(&mut *gone);
                gone.extend(previous.into_iter().filter_map(keep));
            }
        }
        let count = went.len();
        // (Released outside the lock.)
        drop(went);
        tracing::info!(
            "PC renderer: pictures anew: {count} given up went before others are made, {} MiB (and {} are held), after {after:.1} + {:.1} ms",
            bytes >> 20,
            held >> 20,
            began.elapsed().as_secs_f32() * 1e3 - after
        );
    }

    /// The texture of an object, if it has one.
    #[inline]
    pub(crate) fn get(&self, object: usize) -> Option<Arc<Tex>> {
        self.live.shard(object).read().unwrap_or_else(|e| e.into_inner()).get(&object).inspect(|t| self.used(t)).cloned()
    }

    /// Something uses it in this frame.
    #[inline]
    pub(crate) fn used(&self, t: &Tex) {
        let (now, last) = (self.frame.load(Relaxed), t.used.load(Relaxed));
        // (Written only when it changes: many threads ask for the same ones.)
        if last != now {
            t.used.store(now, Relaxed);
            if super::lives::listens() && last + REST_IDLE <= now {
                super::lives::back(now);
            }
        }
        super::lives::names(t.id);
        let play = self.play_frame.load(Relaxed);
        if t.play_used.load(Relaxed) != play {
            t.play_used.store(play, Relaxed);
        }
    }

    /// Lock-free touch from ready-table borrows (`Views::write_entry`) where only `Tex::id` is at hand.
    #[inline]
    pub(crate) fn touch_id(&self, id: u32) {
        if id != 0 {
            let play = self.play_frame.load(Relaxed);
            let slot = &self.used_by_id[(id as usize) & (USED_RING - 1)];
            if slot.load(Relaxed) != play {
                slot.store(play, Relaxed);
            }
        }
    }

    #[inline]
    fn last_touched(&self, t: &Tex) -> u64 {
        t.play_used.load(Relaxed).max(self.used_by_id[(t.id as usize) & (USED_RING - 1)].load(Relaxed))
    }

    #[cfg(test)]
    pub(super) fn mark_alias_object_for_test(&self, object: usize) {
        self.test_alias_objects.lock().unwrap_or_else(|e| e.into_inner()).insert(object);
    }

    /// Whether the last frame drew the world. When play stops, the returns just before it are taken back ([`COLD_LEAVING`]).
    pub(super) fn set_in_play(&self, in_play: bool) {
        if !self.in_play.swap(in_play, Relaxed) || in_play {
            return;
        }
        let now = self.frame.load(Relaxed);
        for meta in self.cold_meta.lock().unwrap_or_else(|e| e.into_inner()).values_mut() {
            let Some((at, returns, soon_returns, pinned)) = meta.counted.take() else { continue };
            if now.saturating_sub(at) > COLD_LEAVING {
                continue;
            }
            if meta.pinned && !pinned {
                self.counts.cold_pinned.fetch_sub(1, Relaxed);
            }
            (meta.returns, meta.soon_returns, meta.pinned) = (returns, soon_returns, pinned);
        }
    }

    #[cfg(test)]
    pub(super) fn advance_frame_for_test(&self, delta: u64) {
        self.frame.fetch_add(delta, Relaxed);
    }

    #[cfg(test)]
    pub(super) fn advance_play_frame(&self, delta: u64) {
        self.play_frame.fetch_add(delta, Relaxed);
    }

    #[cfg(test)]
    pub(super) fn reclaim_cold_for_test(&self, tight_card: bool) -> u64 {
        self.reclaim_cold_with(true, tight_card, Pressure::Normal, false, 0)
    }

    /// Reclaims cold alias-pool render targets (`in_pool`, `>= 1 MiB`) back to `NULL` views and `Unborn`
    /// entries when VRAM exceeds the card tier's high-water mark, pinning recurring gameplay targets so
    /// steady-state play avoids repeated `CreateCommittedResource3` rebirth hitches. `going`: bytes already on their way out in this frame.
    fn reclaim_cold_alias(&self, going: u64) -> u64 {
        let mode = cold_mode();
        if mode == ColdMode::Off {
            return 0;
        }
        let dedicated = card::get().map_or(0, |c| c.memory);
        let [used, room] = {
            let seen = card::seen();
            if seen[1] != 0 { seen } else { card::memory_used().unwrap_or([0, 0]) }
        };
        let tight_card = super::pressure::is_tight_card(dedicated, room);
        let pressure = limit::pressure();
        let short = card::short();
        if mode != ColdMode::Always {
            if room == 0 && !short && pressure != Pressure::Tight {
                return 0;
            }
            let (_, target) = super::pressure::target_for(room, dedicated);
            let high_water_pct = if tight_card { 88 } else { 90 };
            let high_water = target.saturating_mul(high_water_pct) / 100;
            if !short && pressure != Pressure::Tight && used < high_water {
                return 0;
            }
        }
        self.reclaim_cold_with(mode == ColdMode::Always, tight_card, pressure, short, going)
    }

    fn reclaim_cold_with(&self, force: bool, tight_card: bool, pressure: Pressure, short: bool, going: u64) -> u64 {
        let batch = if force || short { COLD_BATCH_TARGETS_URGENT } else { COLD_BATCH_TARGETS };
        // (Only a refusal is a reason to take all a sweep may: that memory counts as short says by how much.)
        let refused = short && card::refused();
        let sweep = if force || refused {
            Sweep { cap_bytes: 128 << 20, excess: u64::MAX, batch, last_resort: refused }
        } else if short || pressure == Pressure::Tight {
            let excess = self.shortfall_now().saturating_sub(going);
            Sweep { cap_bytes: 64 << 20, excess, batch, last_resort: true }
        } else {
            let dedicated = card::get().map_or(0, |c| c.memory);
            let [used, room] = {
                let seen = card::seen();
                if seen[1] != 0 { seen } else { card::memory_used().unwrap_or([0, 0]) }
            };
            let (_, target) = super::pressure::target_for(room, dedicated);
            let high_water = target.saturating_mul(if tight_card { 88 } else { 90 }) / 100;
            let over = used >= target;
            let excess = used.saturating_sub(high_water).max(COLD_MIN_BYTES).saturating_sub(going);
            Sweep { cap_bytes: if over { 64 << 20 } else { 32 << 20 }, excess, batch, last_resort: false }
        };
        self.sweep_cold(tight_card, pressure, sweep)
    }

    /// Cold targets go, the largest first; the pinned ones, if the sweep may take them at all, only after every other one.
    fn sweep_cold(&self, tight_card: bool, pressure: Pressure, sweep: Sweep) -> u64 {
        let Sweep { cap_bytes, mut excess, batch: batch_limit, last_resort } = sweep;
        if excess == 0 {
            return 0;
        }
        let now_play = self.play_frame.load(Relaxed);
        let base_rest = cold_base_rest(tight_card, pressure);
        let mut candidates: Vec<(usize, Arc<Tex>, u64, u64, bool)> = Vec::new();
        for shard in &self.live.shards {
            let by_object = shard.0.read().unwrap_or_else(|e| e.into_inner());
            let copied = self.copied.read().unwrap_or_else(|e| e.into_inner());
            let meta = self.cold_meta.lock().unwrap_or_else(|e| e.into_inner());
            candidates.extend(by_object.iter().filter_map(|(&object, t)| {
                if !t.in_alias_pool || t.in_place.is_some() || t.shares.is_some() || t.presented.load(Relaxed) {
                    return None;
                }
                let bytes = t.bytes();
                if bytes < COLD_MIN_BYTES || (t.address != 0 && copied.get(&t.address) == Some(&object)) {
                    return None;
                }
                let m = meta.get(&object).copied().unwrap_or_default();
                if m.pinned && !last_resort {
                    return None;
                }
                let rest_needed = base_rest << m.returns.min(COLD_DOUBLED);
                let touched = self.last_touched(t);
                (now_play.saturating_sub(touched) >= rest_needed).then_some((object, t.clone(), bytes, now_play.saturating_sub(rest_needed), m.pinned))
            }));
        }
        if candidates.is_empty() {
            return 0;
        }
        candidates.sort_unstable_by_key(|c| (c.4, std::cmp::Reverse(c.2), c.0));
        let (mut freed, mut count) = (0u64, 0usize);
        for (object, candidate, bytes, max_touched, _) in candidates {
            if freed >= cap_bytes || excess == 0 || count >= batch_limit {
                break;
            }
            let Some(evicted) = self.live.remove_if(object, candidate.id, self.opt2, |t| !t.presented.load(Relaxed) && self.last_touched(t) <= max_touched) else {
                continue;
            };
            {
                let mut meta = self.cold_meta.lock().unwrap_or_else(|e| e.into_inner());
                let entry = meta.entry(object).or_default();
                entry.evicted = true;
                entry.tight_card = tight_card;
                entry.evicted_at = now_play;
            }
            let actual = evicted.bytes();
            self.counts.cold_evicted.fetch_add(1, Relaxed);
            self.counts.cold_evicted_bytes.fetch_add(actual, Relaxed);
            crate::journal::given_back(object);
            if let Some(tell) = self.rested.get() {
                tell(object);
            }
            self.retire(evicted);
            freed = freed.saturating_add(actual);
            excess = excess.saturating_sub(bytes);
            count += 1;
        }
        freed
    }

    /// The engine's pages behind the texture of `object`, if they are all known.
    fn pages(&self, object: usize, t: &Tex) -> Option<Arc<[u64]>> {
        let changes = crate::system::memory::pool_changes();
        let mut kept = t.pages.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((as_of, pages)) = &*kept && *as_of == changes {
            return pages.clone();
        }
        let pages = self.pages_at(object, *t.lies_at.get_or_init(|| Self::place_of(object).unwrap_or_default()));
        *kept = Some((changes, pages.clone()));
        pages
    }

    fn pages_of(&self, object: usize) -> Option<Arc<[u64]>> {
        self.pages_at(object, Self::place_of(object).unwrap_or_default())
    }

    fn pages_at(&self, object: usize, (address, bytes): (u64, u64)) -> Option<Arc<[u64]>> {
        #[cfg(test)]
        if let Some(pages) = self.test_pages.lock().unwrap_or_else(|e| e.into_inner()).get(&object) {
            return Some(pages.clone());
        }
        #[cfg(not(test))]
        let _ = object;
        crate::system::memory::pool_pages_of(address, bytes)
    }

    /// Where the engine has the texture of `object`, and how much it takes there.
    fn place_of(object: usize) -> Option<(u64, u64)> {
        // (Small numbers are names of our own, and no addresses.)
        if object < 0x1_0000 {
            return None;
        }
        let Some(What::Texture { desc, address }) = resources::what(object) else { return None };
        let bytes = sizes::of(&desc)?.bytes;
        (address != 0 && !super::files::is_handle(address)).then_some((address, bytes))
    }

    /// Targets with nothing left in them give their memory back ([`Dead`]), the largest first and a few at a time. Their objects stay the engine's, and
    /// [`Self::of`] makes them anew. What the map, a photograph or a room once needed stays otherwise until the engine gives it up, and it gives up few.
    ///
    /// Only frames of the world count, so what waits behind a menu does not grow old, and one that came back has to wait four times as long for the next
    /// time.
    fn dead_go(&self, rules: Dead, short: bool) -> (usize, u64) {
        let began = Instant::now();
        let all = self.all();
        let play = self.play_frame.load(Relaxed);
        let waits: Vec<Option<u64>> = {
            let copied = self.copied.read().unwrap_or_else(|e| e.into_inner());
            let meta = self.dead_meta.lock().unwrap_or_else(|e| e.into_inner());
            let wait = |(object, t): &(usize, Arc<Tex>)| {
                let may = t.rests && t.title.drawn() && t.in_place.is_none() && t.shares.is_none() && t.lamps.get().is_none() && !t.presented.load(Relaxed);
                if !may || t.bytes() < DEAD_LEAST || t.address != 0 && copied.get(&t.address) == Some(object) {
                    return None;
                }
                let returns = meta.get(object).map_or(0, |m| m.1).min(4);
                Some(play.saturating_sub(self.last_touched(t)) >> (2 * returns)).filter(|&quiet| quiet >= UNWRITTEN)
            };
            all.iter().map(wait).collect()
        };
        // (Where everything lies takes a while to look up: only if somebody may go by it.)
        let by_others = (rules.early || short && rules.pages) && waits.iter().flatten().any(|&quiet| quiet >= BURIED_EARLY)
            || short && rules.over && waits.iter().flatten().any(|&quiet| quiet >= OVER);
        let lies: Vec<Lies> = if by_others { all.iter().map(|(object, t)| self.lies(*object, t)).collect() } else { Vec::new() };
        let buried = alias::buried(&lies, crate::system::memory::pool_moved_in());
        let mut these: Vec<(u64, usize, u64)> = (0..all.len())
            .filter_map(|n| {
                let (t, quiet) = (&all[n].1, waits[n]?);
                let over = || lies.get(n).is_some_and(|l| alias::written_over(&lies, l));
                let over = short && rules.over && quiet >= OVER && over();
                let after = rules.after(short, quiet, t.watch.written() == 0, buried.get(n) == Some(&true), over)?;
                Some((t.bytes(), n, after))
            })
            .collect();
        these.sort_unstable_by_key(|&(bytes, n, _)| (std::cmp::Reverse(bytes), n));
        let (mut count, mut freed) = (0, 0);
        for (bytes, n, after) in these {
            if count >= DEAD_MOST || freed >= DEAD_BYTES {
                break;
            }
            let (object, t) = &all[n];
            let unwritten = t.watch.written() == 0;
            // (Somebody may have begun something with it just now: that is marked under the same lock.)
            let still = |t: &Arc<Tex>| play.saturating_sub(self.last_touched(t)) >= after && (t.watch.written() == 0) == unwritten;
            let Some(gone) = self.live.remove_if(*object, t.id, self.opt2, still) else { continue };
            self.dead_meta.lock().unwrap_or_else(|e| e.into_inner()).entry(*object).or_default().0 = true;
            if let Some(tell) = self.rested.get() {
                tell(*object);
            }
            self.retire(gone);
            if unwritten {
                self.counts.unwritten[0].fetch_add(1, Relaxed);
                self.counts.unwritten[1].fetch_add(bytes, Relaxed);
            }
            (count, freed) = (count + 1, freed + bytes);
        }
        self.counts.dead_us.fetch_max(began.elapsed().as_micros() as u64, Relaxed);
        if count != 0 {
            self.counts.dead[1].fetch_add(freed, Relaxed);
            if self.counts.dead[0].fetch_add(count as u64, Relaxed) < 200 {
                tracing::info!("PC renderer: {count} targets with nothing left in them give {} MiB back, found in {} us", freed >> 20, began.elapsed().as_micros());
            }
        }
        (count, freed)
    }

    fn lies(&self, object: usize, t: &Tex) -> Lies {
        let (at, bytes) = *t.lies_at.get_or_init(|| Self::place_of(object).unwrap_or_default());
        Lies { at, bytes, pages: self.pages(object, t), written: t.watch.written() }
    }

    /// Whether a texture of this kind can share its memory: one part, which a single barrier names whole, and nothing beside it.
    fn can_share(title: &Shape, format: u32) -> bool {
        title.samples == 1 && title.mips == 1 && title.depth <= 1 && title.drawn() && !matches!(format, 19 | 44) && title.flags & (DEPTH | UNORDERED) != DEPTH | UNORDERED
    }

    /// The texture of `object` in memory it shares, if it was chosen for that ([`Self::gather`]); and whether another lies there already.
    #[expect(clippy::too_many_arguments, reason = "what a texture is made of")]
    fn place(
        &self,
        object: usize,
        title: &Shape,
        format: u32,
        desc: &D3D12_RESOURCE_DESC1,
        layout: D3D12_BARRIER_LAYOUT,
        casts: &[DXGI_FORMAT],
        clear: Option<&D3D12_CLEAR_VALUE>,
    ) -> Option<(ID3D12Resource, Shares, bool)> {
        if object == 0 || !alias::enabled() || !self.pool.ready() || !self.pool.knows(object) || !Self::can_share(title, format) {
            return None;
        }
        let pages = self.pages_of(object)?;
        let (resource, slot, with_another) = self.pool.place(&self.cards.device, object, &pages, desc, layout, casts, clear)?;
        Some((resource, Shares { slot, pages }, with_another))
    }

    /// The texture of `object` goes, and the next one is made when something is done with the object again.
    fn goes(&self, object: usize, id: u32) {
        let Some(t) = self.live.remove(object, id, self.opt2) else { return };
        if let Some(tell) = self.rested.get() {
            tell(object);
        }
        self.retire(t);
    }

    /// A frame ended: targets that may not share any longer part, and others that can are put together.
    fn take_turns(&self, now: u64, in_world: bool) {
        let ready = self.pool.ready();
        self.part(ready);
        if ready && in_world && now.is_multiple_of(GATHER_LOOK) {
            self.gather();
        }
    }

    /// Those whose memory holds their texels keep it, alone from then on. All others of that heap have lost theirs to them already, and go.
    fn part(&self, ready: bool) {
        let changes = crate::system::memory::pool_changes();
        let mut sharing = self.sharing.lock().unwrap_or_else(|e| e.into_inner());
        let (all, as_of) = &mut *sharing;
        let moved = std::mem::replace(as_of, changes) != changes;
        let there: Vec<(usize, Arc<Tex>)> = all.iter().filter_map(|(object, t)| Some((*object, t.upgrade().filter(|t| !t.let_go.load(Relaxed))?))).collect();
        let broken: Vec<Arc<alias::Slot>> = there
            .iter()
            .filter_map(|(object, t)| {
                let its = t.shares.as_ref()?;
                let other = || moved && self.pages_of(*object).is_none_or(|pages| pages != its.pages);
                (!ready || its.slot.is_broken() || t.presented.load(Relaxed) || other()).then(|| its.slot.clone())
            })
            .collect();
        let parts = |t: &Tex| t.shares.as_ref().is_some_and(|its| broken.iter().any(|slot| Arc::ptr_eq(slot, &its.slot)));
        all.retain(|(_, t)| t.upgrade().is_some_and(|t| !t.let_go.load(Relaxed) && !parts(&t)));
        drop(sharing);
        for (object, t) in there.iter().filter(|(_, t)| parts(t)) {
            self.pool.refuse(*object);
            self.pool.parted();
            if t.shares.as_ref().and_then(|its| its.slot.owner()) != Some(t.id) {
                self.goes(*object, t.id);
            }
        }
    }

    /// Targets that one segment a frame writes, in every frame, and that lie over one another in the engine's pool are to share a heap: they go, and are
    /// made there when something is done with them again, in the next frame.
    fn gather(&self) {
        let now = alias::now();
        let could = |(object, t): &(usize, Arc<Tex>)| {
            t.rests && t.shares.is_none() && t.beside.is_none() && t.in_place.is_none() && t.lamps.get().is_none() && !t.presented.load(Relaxed)
                && t.own_bytes >= alias::LEAST && Self::can_share(&t.title, t.format) && t.watch.may_share(now) && !self.pool.knows(*object)
        };
        let all: Vec<_> = self.all().into_iter().filter(could).collect();
        let these: Vec<(alias::Candidate, u32)> =
            all.iter().filter_map(|(object, t)| Some((alias::Candidate { object: *object, bytes: t.own_bytes, pages: self.pages(*object, t)? }, t.id))).collect();
        let candidates: Vec<alias::Candidate> = these.iter().map(|(c, _)| c.clone()).collect();
        let mut bytes = 0;
        for group in alias::groups(&candidates) {
            let its = group.iter().map(|&n| candidates[n].bytes).sum::<u64>();
            if bytes != 0 && bytes + its > GATHER_BYTES {
                break;
            }
            bytes += its;
            self.pool.adopt(&group.iter().map(|&n| &candidates[n]).collect::<Vec<_>>());
            group.iter().for_each(|&n| self.goes(candidates[n].object, these[n].1));
            let largest = group.iter().map(|&n| candidates[n].bytes).max().unwrap_or(0);
            tracing::info!("PC renderer: {} targets with {} MiB are to share {} MiB ({}=1)", group.len(), its >> 20, largest >> 20, alias::SWITCH);
        }
    }

    /// The pages the engine would have behind an object, for a test.
    #[cfg(test)]
    pub(super) fn lay_on_pages(&self, object: usize, pages: &[u64]) {
        self.test_pages.lock().unwrap().insert(object, pages.into());
    }

    /// With every rule on, or none.
    #[cfg(test)]
    pub(super) fn with_dead(mut self, on: bool) -> Textures {
        self.dead = Dead { over: on, pages: on, early: on, unwritten: on };
        self
    }

    #[cfg(test)]
    pub(super) fn dead_go_now(&self) -> (usize, u64) {
        self.dead_go(self.dead, false)
    }

    #[cfg(test)]
    pub(super) fn gather_now(&self) {
        self.gather();
    }

    #[cfg(test)]
    pub(super) fn part_now(&self) {
        self.part(self.pool.ready());
    }

    /// Whether the object's texture is still the one with this number. (No use of it.)
    pub(crate) fn still(&self, object: usize, id: u32) -> bool {
        self.live.shard(object).read().unwrap_or_else(|e| e.into_inner()).get(&object).is_some_and(|t| t.id == id)
    }

    /// Gives back the large targets nothing has used for [`REST_IDLE`] frames. Their objects stay the engine's, and [`Self::of`] makes them anew.
    fn rest(&self, now: u64) {
        let idle = |t: &Tex| t.used.load(Relaxed) + REST_IDLE <= now;
        let mut due = Vec::new();
        self.resting.lock().unwrap_or_else(|e| e.into_inner()).retain(|(object, t)| {
            let Some(t) = t.upgrade() else { return false };
            if t.presented.load(Relaxed) {
                return false;
            }
            if !idle(&t) {
                return true;
            }
            let by_object = self.live.shard(*object).read().unwrap_or_else(|e| e.into_inner());
            if !by_object.get(object).is_some_and(|o| o.id == t.id) {
                return false;
            }
            drop(by_object);
            // (Somebody may have asked for it just now.)
            if !idle(&t) {
                return true;
            }
            let Some(t) = self.live.remove(*object, t.id, self.opt2) else { return false };
            due.push((*object, t));
            false
        });
        if due.is_empty() {
            return;
        }
        let (count, bytes) = (due.len() as u64, due.iter().map(|(_, t)| t.bytes()).sum::<u64>());
        self.counts.rested.fetch_add(count, Relaxed);
        self.counts.rested_bytes.fetch_add(bytes, Relaxed);
        for (object, t) in due {
            crate::journal::given_back(object);
            // (The views let go of it first, then it waits for its frames.)
            if let Some(tell) = self.rested.get() {
                tell(object);
            }
            self.retire(t);
        }
        tracing::info!("PC renderer: {count} large targets nothing used for {REST_IDLE} frames are given back, {} MiB", bytes >> 20);
    }

    /// Checking identity or existence does not need a temporary strong owner.
    #[inline]
    pub(super) fn id_of(&self, object: usize) -> Option<u32> {
        if self.opt2 {
            self.live.shard(object).read().unwrap_or_else(|e| e.into_inner()).get(&object).map(|t| t.id)
        } else {
            self.get(object).map(|t| t.id)
        }
    }

    /// A texture in memory at `address` is ours because something is copied into it.
    pub(crate) fn copied(&self, address: u64, object: usize) {
        if address != 0 {
            self.copied.write().unwrap_or_else(|e| e.into_inner()).insert(address, object);
        }
    }
    /// Its object, for a view that names it by the address.
    pub(crate) fn copied_at(&self, address: u64) -> Option<usize> {
        if self.opt2 && address == 0 {
            return None;
        }
        let object = *self.copied.read().unwrap_or_else(|e| e.into_inner()).get(&address)?;
        self.id_of(object).map(|_| object)
    }

    /// A frame ended: what was released [`FRAMES`] ago is used by no list.
    pub(crate) fn frame(&self) {
        let now = self.frame.fetch_add(1, Relaxed) + 1;
        let in_world = super::frames::in_world_now();
        self.set_in_play(in_world);
        if in_world {
            self.play_frame.fetch_add(1, Relaxed);
        }
        let mut done = Vec::new();
        let mut bytes = 0;
        {
            let mut gone = self.gone.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(retired) = &self.retired_bytes {
                if gone.front().is_some_and(|g| g.frame + FRAMES <= now) {
                    // retire samples the frame while holding gone. A room check preserves this order.
                    let n = gone.partition_point(|g| g.frame + FRAMES <= now);
                    let mut waiting = 0;
                    done.reserve(n);
                    for g in gone.drain(..n) {
                        bytes += g.tex.bytes();
                        if !g.held {
                            waiting += g.tex.bytes();
                        }
                        done.push(g);
                    }
                    self.waiting.fetch_sub(waiting, Relaxed);
                    retired.fetch_sub(bytes, Relaxed);
                }
            } else {
                while gone.front().is_some_and(|g| g.frame + FRAMES <= now) {
                    done.extend(gone.pop_front());
                }
                self.waiting.fetch_sub(done.iter().filter(|g| !g.held).map(|g| g.tex.bytes()).sum(), Relaxed);
                bytes = done.iter().map(|g| g.tex.bytes()).sum();
            }
        }
        let mut idle = Vec::new();
        {
            let mut all = self.idle.lock().unwrap_or_else(|e| e.into_inner());
            while let Some((_, twins)) = all.pop_front_if(|(frame, _)| *frame + FRAMES <= now) {
                bytes += twins.bytes;
                idle.push(twins);
            }
        }
        self.tell_of_many(bytes);
        if self.thrift.evict && done.iter().any(|g| Arc::strong_count(&g.tex) > 1) {
            // The last holder frees it. Until then it stands in no other book, so remember that it is there.
            let held = done.iter().filter(|g| Arc::strong_count(&g.tex) > 1);
            self.held.lock().unwrap_or_else(|e| e.into_inner()).extend(held.map(|g| Held { frame: now, id: g.tex.id, tex: Arc::downgrade(&g.tex), told: false }));
        }
        // Only ordinary frame retirement is deferred. make_room_at frees immediately.
        if !done.is_empty() && let Some(drops) = &self.drops {
            drops.release(done);
        }
        if !idle.is_empty() && let Some(drops) = &self.drops {
            drops.hand(Release::Twins(idle));
        }
        let pressure = limit::pressure();
        let shortfall = if pressure == Pressure::Tight && now.is_multiple_of(LOOKS) { self.shortfall_now() } else { 0 };
        let went = self.trim(now, pressure, shortfall);
        if now % REST_LOOK == 0 {
            self.rest(now);
        }
        if in_world && now.is_multiple_of(COLD_LOOK) {
            self.reclaim_cold_alias(went);
        }
        alias::frame_ended();
        if in_world && now.is_multiple_of(DEAD_LOOK) && self.dead.any() {
            self.dead_go(self.dead, card::short() || limit::pressure() == Pressure::Tight);
        }
        if alias::enabled() {
            self.take_turns(now, in_world);
        }
    }

    /// The log hears of a frame in which the game made its pictures anew (after some of its settings changed): both the old and the new ones take
    /// memory of the card for a while.
    fn tell_of_many(&self, freed: u64) {
        let c = &self.counts;
        let [made, given_up] = [&c.bytes, &c.given_up].map(|n| n.load(Relaxed));
        let [made, given_up] = [made - c.before[0].swap(made, Relaxed), given_up - c.before[1].swap(given_up, Relaxed)].map(|n| n >> 20);
        let freed = freed >> 20;
        if made.max(given_up).max(freed) >= MANY {
            let memory = super::card::memory().map(super::card::memory_line).unwrap_or_default();
            tracing::info!("PC renderer: pictures anew in frame {}: {made} MiB made, {given_up} given up, {freed} freed; {memory}", self.frame.load(Relaxed));
        }
    }

    /// Every texture there is, for the debug view.
    pub(crate) fn all(&self) -> Vec<(usize, Arc<Tex>)> {
        let mut out = Vec::new();
        for shard in &self.live.shards {
            let by_object = shard.0.read().unwrap_or_else(|e| e.into_inner());
            out.extend(by_object.iter().map(|(&o, t)| (o, t.clone())));
        }
        out
    }

    /// The one with this number.
    pub(super) fn numbered(&self, id: u32) -> Option<Arc<Tex>> {
        self.live.numbered(id)
    }

    /// The bytes of those that are there.
    pub(super) fn bytes_there(&self) -> u64 {
        self.live.bytes_there()
    }

    pub(crate) fn line(&self) -> String {
        let c = &self.counts;
        let now = [self.frame.load(Relaxed), c.rows.load(Relaxed), c.row_bytes.load(Relaxed), c.rows_left.load(Relaxed), c.left_bytes.load(Relaxed)];
        let before = std::mem::replace(&mut *c.said.lock().unwrap_or_else(|e| e.into_inner()), now);
        let since: [f64; 5] = std::array::from_fn(|i| now[i].saturating_sub(before[i]) as f64);
        let a_frame = |i: usize| since[i] / since[0].max(1.0);
        const MIB: f64 = (1 << 20) as f64;
        let (mut targets, mut depth, mut unordered, mut twins, mut in_place) = (0, 0, 0, 0, 0);
        let (mut may, mut have, mut twin_bytes) = (0, 0, 0);
        let (mut there, mut bytes) = (0usize, 0u64);
        for shard in &self.live.shards {
            let by_object = shard.0.read().unwrap_or_else(|e| e.into_inner());
            for t in by_object.values() {
                targets += usize::from(t.title.flags & TARGET != 0);
                depth += usize::from(t.depth());
                unordered += usize::from(t.title.flags & UNORDERED != 0);
                may += usize::from(t.has_beside());
                if let Some(both) = t.twins() {
                    have += 1;
                    twins += both.all().count();
                    twin_bytes += both.bytes;
                }
                in_place += usize::from(t.in_place.is_some());
                there += 1;
                bytes += t.bytes();
            }
        }
        let mut ahead = self.cards.copies.as_ref().map_or_else(String::new, |copies| {
            format!("; {} copy destinations prepared, {} used", copies.made.load(Relaxed), copies.hits.load(Relaxed))
        });
        ahead.extend(self.cards.spares.as_ref().map(spare::Spares::line));
        ahead.extend(super::placed_rt::line());
        let leaving: u64 = self.idle.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, t)| t.bytes).sum();
        let held: Vec<_> = self.held.lock().unwrap_or_else(|e| e.into_inner()).iter().filter_map(|h| h.tex.upgrade()).collect();
        let held_bytes: u64 = held.iter().map(|t| t.bytes()).sum();
        format!(
            "textures: {there} there with {} MiB; {} given back as idle with {} MiB; {} cold-reclaimed with {} MiB ({} reborn, {} pinned); {} made ({} at a used address, {} released, {} failed, {} depth ones with another for shaders to write, {} in place of a file's), {} MiB asked for in all; {} the title's processor \
             may read, for which {} copies carried {} MiB ({} put off by a frame, {} with {} MiB left out as nobody has the address; in each of the last {} frames {:.1} with {:.2} MiB, and {:.1} \
             with {:.2} MiB left out); live flags (overlap): {targets} targets, {depth} depth, {unordered} UAV; {twins} extra planes, {in_place} in place; {} MiB retired, {} allocation queries reused{ahead}; \
             twins: {have} of {may} depth ones shaders may write have theirs, twins_mib {} ({} made again, {} refused; {} evicted with {} MiB, {} MiB of them on their way); \
             {} given up are held yet with {} MiB, {} places emptied of such",
            bytes >> 20,
            c.rested.load(Relaxed),
            c.rested_bytes.load(Relaxed) >> 20,
            c.cold_evicted.load(Relaxed),
            c.cold_evicted_bytes.load(Relaxed) >> 20,
            c.cold_returned.load(Relaxed),
            c.cold_pinned.load(Relaxed),
            c.made.load(Relaxed),
            c.again.load(Relaxed),
            c.released.load(Relaxed),
            c.failed.load(Relaxed),
            c.twins.load(Relaxed),
            c.taken_over.load(Relaxed),
            c.bytes.load(Relaxed) >> 20,
            c.in_place.load(Relaxed),
            c.rows.load(Relaxed),
            c.row_bytes.load(Relaxed) >> 20,
            c.rows_later.load(Relaxed),
            now[3],
            now[4] >> 20,
            since[0],
            a_frame(1),
            a_frame(2) / MIB,
            a_frame(3),
            a_frame(4) / MIB,
            self.given_up() >> 20,
            self.cards.sizes.hits.load(Relaxed),
            twin_bytes >> 20,
            c.twins_again.load(Relaxed),
            c.twins_refused.load(Relaxed),
            c.twins_went.load(Relaxed),
            c.twins_went_bytes.load(Relaxed) >> 20,
            leaving >> 20,
            held.len(),
            held_bytes >> 20,
            c.outlived.load(Relaxed)
        ) + &self.dead_line()
            + &self.pool.line()
    }

    fn dead_line(&self) -> String {
        if !self.dead.any() {
            return String::new();
        }
        let [n, bytes, back] = self.counts.dead.each_ref().map(|n| n.load(Relaxed));
        let [never, never_bytes] = self.counts.unwritten.each_ref().map(|n| n.load(Relaxed));
        format!(
            "; {n} with nothing left in them gave {} MiB back, of those {never} with {} MiB never written, and {back} were made again (looked for in {} us at the most)",
            bytes >> 20,
            never_bytes >> 20,
            self.counts.dead_us.load(Relaxed)
        )
    }
}

/// A view description from its words.
pub(crate) fn as_desc<T, const N: usize>(words: &[u32; N]) -> T {
    assert!(size_of::<T>() <= size_of::<[u32; N]>());
    // SAFETY: the D3D12 view descriptions are plain words in this order (`decode`'s test holds the layout to it).
    unsafe { words.as_ptr().cast::<T>().read_unaligned() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;
    use std::sync::mpsc::{Sender, channel};
    use std::thread::{ThreadId, current};
    use windows::Win32::Graphics::Direct3D::ID3DDestructionNotifier;

    thread_local! {
        /// How often this thread has raised a target's residency priority.
        pub(super) static KEPT_TARGETS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }

    thread_local! {
        /// What another thread does while a texture is made and not known yet ([`Textures::of`]).
        pub(super) static MEANWHILE: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn words(dimension: u32, width: u32, height: u32, depth: u32, mips: u32, format: u32, samples: u32, flags: u32) -> [u32; 14] {
        [dimension, 0, 0, 0, width, 0, height, depth | mips << 16, format, samples, 0, 0, flags, 0]
    }

    #[test]
    fn clear_uses_the_bound_engine_texture_and_its_current_tracker_entry() {
        use crate::title::put;

        let mut context = vec![0u8; at::TARGET_COUNT + 4];
        let ctx = context.as_mut_ptr() as usize;
        let mut texture = [0usize; 5];
        let object = texture.as_mut_ptr() as usize;
        let view = [0usize, object];
        let mut globals = [2usize, 0];
        let trackers = globals.as_mut_ptr() as usize + 8;
        let mut table = [0usize; 2];
        let mut record = [0u8; 0x200];
        let tracker = record.as_mut_ptr() as usize;
        let api = 0x1234usize;
        // SAFETY: these arrays stand in for the context, view, texture, table and tracker.
        // The resource key is deliberately not a pointer to the engine texture.
        unsafe {
            put(ctx + 0x1220c, 1u8);
            put(ctx + at::TARGET_COUNT, 2u32);
            put(ctx + at::TARGETS + 8, view.as_ptr() as usize);
            put(ctx + at::DEPTH, view.as_ptr() as usize);
            put(object + 0x20, api);
            let read = |depth| tracked_clear(ctx, trackers, api, depth);
            assert!(read(false).is_none()); // slot zero
            put(object + 0x12, 2u16);
            assert!(read(false).is_none()); // no table
            put(trackers, table.as_mut_ptr() as usize);
            assert!(read(false).is_none()); // no tracker
            put(table.as_mut_ptr() as usize + 8, tracker);
            put(tracker + 0x80, 2u16);
            let value = tracker + 0x84 + 2 * 0x60;
            let colour = [-0.0f32, 0.25, -1.5, 17.0];
            put(value, colour);
            assert_eq!(read(false).unwrap().Color.map(f32::to_bits), colour.map(f32::to_bits));
            assert!(tracked_clear(ctx, trackers, api + 1, false).is_none());
            assert!(tracked_clear(ctx, 0, api, false).is_none());
            assert!(tracked_clear(0, trackers, api, true).is_none());
            assert!(tracked_clear(ctx, trackers, 0, true).is_none());
            put(value + 4, 37u8);
            for depth in [0.0f32, 0.5, 1.0] {
                put(value, depth);
                let ds = read(true).unwrap().DepthStencil;
                assert_eq!((ds.Depth, ds.Stencil), (depth, 37));
            }
            for depth in [-0.1, 1.1, f32::NAN, f32::INFINITY] {
                put(value, depth);
                assert_eq!(read(true).unwrap_or_default().DepthStencil, D3D12_DEPTH_STENCIL_VALUE::default());
            }
            put(object + 0x12, 3u16);
            assert!(read(false).is_none());
        }
    }

    #[test]
    fn optimized_clears_require_a_concrete_permitted_view() {
        for flags in [0, UNORDERED, 8] {
            assert_eq!(clear_format(28, flags, &[]), None);
        }
        for invalid in [0, 5, 19, 20, 21, 40, 44, 45, 47, 55, 70, 77, 82, 94, 99] {
            assert_eq!(clear_format(invalid, TARGET, &[]), None);
        }
        assert_eq!(clear_format(27, DEPTH, &[]), None);
        for (typed, base) in DEPTH_FORMATS {
            for used in [typed, base] {
                assert_eq!(clear_format(used, DEPTH, &[]), Some(DXGI_FORMAT(typed as i32)));
            }
        }
        for used in [27, 28] {
            assert_eq!(clear_format(used, TARGET, &[DXGI_FORMAT(29)]), None);
            assert_eq!(clear_format(used, TARGET, &[DXGI_FORMAT(29), DXGI_FORMAT(28)]), Some(DXGI_FORMAT(28)));
        }
        let (views, list) = cast_formats(28, true, true, true);
        let (ordinary, old_list) = cast_formats(28, true, true, false);
        assert_eq!(views, ordinary);
        assert!(!old_list.contains(&DXGI_FORMAT(28)));
        assert!(list.starts_with(&old_list));
        assert_eq!(clear_format(28, TARGET | UNORDERED, &list), Some(DXGI_FORMAT(28)));
    }

    #[test]
    fn committed_target_clear_formats_are_accepted_by_the_debug_layer() {
        let debug = std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1");
        let Some(gpu) = Gpu::get() else {
            assert!(!debug, "debug verification requested but no D3D12 device");
            return;
        };
        if debug {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer must be active");
        }
        // SAFETY: no engine pointers. Exercise the production constructor and zero fallback.
        let all = unsafe { Textures::with_trackers(&gpu.device, 0) }.unwrap();
        let enabled = super::super::dlss_inputs::says("LARP_PC_TEX_CLEAR_VALUE");
        for flags in [0, UNORDERED, TARGET, TARGET | UNORDERED, DEPTH, DEPTH | UNORDERED] {
            let value = all.initial_clear(1, flags);
            assert_eq!(value.is_some(), enabled && flags & (TARGET | DEPTH) != 0);
            if let Some(value) = value {
                // SAFETY: every byte of the zero fallback is initialized.
                assert_eq!(unsafe { value.Color }, [0.0; 4]);
            }
        }
        let check = |format, flags, expected| {
            let shape = Shape::of(&words(3, 32, 32, 1, 1, format, 1, flags));
            let t = all.make(shape).unwrap_or_else(|why| panic!("{why}: {:?}", gpu.complaints()));
            assert_eq!(clear_format(t.format, t.flags, &[]), Some(DXGI_FORMAT(expected as i32)), "{shape:?}");
            let complaints = gpu.complaints();
            assert!(complaints.is_empty(), "{shape:?}: {}", complaints.join(" | "));
        };
        for (typed, base) in DEPTH_FORMATS {
            check(typed, DEPTH, typed);
            check(base, DEPTH | UNORDERED, typed);
        }
        for (srgb, plain) in SRGB {
            check(srgb, TARGET, srgb);
            check(plain, TARGET, plain);
            // Some adapters render to BGRX but cannot make a BGRX UAV.
            let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: DXGI_FORMAT(plain as i32), ..Default::default() };
            // SAFETY: a plain query into this test's structure.
            unsafe { gpu.device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32) }.unwrap();
            if support.Support1.contains(D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW) {
                check(srgb, TARGET | UNORDERED, plain);
            }
        }
        for (i, (original, substitute)) in STAND_INS.into_iter().enumerate() {
            check(original, TARGET, if all.cards.stand_in[i] { substitute } else { original });
        }
        check(42, TARGET | UNORDERED, 42);
        for (base, typed) in [(1, 2), (9, 10), (15, 16), (23, 24), (27, 28), (33, 34), (39, 41), (48, 49), (53, 54), (60, 61), (90, 87), (92, 88)] {
            check(base, TARGET, typed);
        }

        // Exercise the explicit nonzero values independently of the production switch.
        // A successful allocation alone wouldn't catch a mismatched clear at command time.
        use crate::render::layouts::{Bound, Layout, Range, Tracker};
        let colour = [0.25, 0.5, 0.75, 1.0];
        let depth = D3D12_DEPTH_STENCIL_VALUE { Depth: 0.5, Stencil: 7 };
        for (format, flags, value) in [
            (10, TARGET, D3D12_CLEAR_VALUE_0 { Color: colour }),
            (20, DEPTH, D3D12_CLEAR_VALUE_0 { DepthStencil: depth }),
        ] {
            let shape = Shape::of(&words(3, 32, 32, 1, 1, format, 1, flags));
            let tex = Arc::new(all.make_with_clear(0, shape, Some(value)).unwrap());
            let (view, _) = tex.target_view(None, tex.depth()).unwrap();
            let (kind, layout) = if tex.depth() { (D3D12_DESCRIPTOR_HEAP_TYPE_DSV, Layout::Depth) } else { (D3D12_DESCRIPTOR_HEAP_TYPE_RTV, Layout::Target) };
            gpu.run(|list| {
                let mut tracker = Tracker::recording(false);
                tracker.enter(true);
                tracker.bind(&[Bound { tex: tex.clone(), range: Range::whole(&tex), layout }]);
                tracker.emit_transfer(list);
                // SAFETY: the whole texture is writable and the descriptor lives through the clear.
                unsafe {
                    let heap: ID3D12DescriptorHeap =
                        gpu.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: kind, NumDescriptors: 1, ..Default::default() }).unwrap();
                    let at = heap.GetCPUDescriptorHandleForHeapStart();
                    if tex.depth() {
                        gpu.device.CreateDepthStencilView(&tex.resource, Some(&as_desc::<D3D12_DEPTH_STENCIL_VIEW_DESC, 6>(&view)), at);
                        list.ClearDepthStencilView(at, D3D12_CLEAR_FLAG_DEPTH | D3D12_CLEAR_FLAG_STENCIL, depth.Depth, depth.Stencil, None);
                    } else {
                        gpu.device.CreateRenderTargetView(&tex.resource, Some(&as_desc::<D3D12_RENDER_TARGET_VIEW_DESC, 6>(&view)), at);
                        list.ClearRenderTargetView(at, &colour, None);
                    }
                }
                tracker.leave();
                tracker.emit_said(list);
            });
        }
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{}", complaints.join(" | "));
    }

    #[test]
    fn tight_pressure_further_lowers_both_room_thresholds() {
        for (trim, bytes) in [(true, 96 << 20), (false, 256 << 20)] {
            let ordinary = waiting_bytes(trim);
            assert_eq!(waiting_limit(ordinary, Pressure::Normal, true), bytes);
            assert_eq!(waiting_limit(ordinary, Pressure::Small, true), bytes);
            assert_eq!(waiting_limit(ordinary, Pressure::Tight, false), bytes);
            assert_eq!(waiting_limit(ordinary, Pressure::Tight, true), 64 << 20);
        }
        assert_eq!(waiting_limit(1, Pressure::Tight, true), 1);
    }

    #[test]
    fn copy_reserve_shrinks_on_small_cards_and_releases_on_refusal() {
        assert_eq!(Copies::budget(Pressure::Normal, false), 8 << 20);
        for pressure in [Pressure::Small, Pressure::Tight] {
            assert_eq!(Copies::budget(pressure, false), 2 << 20);
        }
        for pressure in [Pressure::Normal, Pressure::Small, Pressure::Tight] {
            assert_eq!(Copies::budget(pressure, true), 0);
        }
    }

    #[test]
    fn copies_use_fresh_exact_resources_without_waiting_or_reusing_live_pixels() {
        let Some(gpu) = Gpu::get() else { return };
        let mut all = Textures::new(&gpu.device).unwrap();
        assert_eq!(all.opt2, super::super::dlss_inputs::says("LARP_PC_TEXTURES_OPT2"));
        let shape = words(3, 256, 256, 1, 9, 78, 1, 0);
        let first = all.of(1, &shape).unwrap();
        assert_eq!(all.cards.copies.is_some(), super::super::dlss_inputs::says("LARP_PC_TEX_HITCH_OPT"));
        if let Some(copies) = &mut all.cards.copies {
            // Finish the queued work, then test the consumer without a race against refills.
            drop(copies.requests.take());
            copies.worker.take().unwrap().join().unwrap();
            let ready = copies.ready.lock().unwrap();
            assert_eq!(ready.len(), 3);
            assert!(ready.iter().all(|s| s.bytes == first.bytes() && s.resource != first.resource));
            assert!(copies.take(&ready[0].desc).is_none(), "a busy reserve must fall through immediately");
            let mut other = ready[0].desc;
            drop(ready);
            other.MipLevels -= 1;
            assert!(copies.take(&other).is_none());
        }
        let other = all.of(2, &words(3, 256, 256, 1, 8, 78, 1, 0)).unwrap();
        assert_eq!(other.title.mips, 8);
        let before = all.cards.sizes.hits.load(Relaxed);
        let next = all.of(3, &shape).unwrap();
        assert_ne!(first.id, next.id);
        assert_ne!(first.resource, next.resource);
        assert_eq!((first.title, &first.casts, first.bytes()), (next.title, &next.casts, next.bytes()));
        assert_eq!(all.bytes_there(), first.bytes() * 2 + other.bytes());
        if let Some(copies) = &all.cards.copies {
            let queried = !all.opt2 && super::super::files::stream_opt();
            assert_eq!(all.cards.sizes.hits.load(Relaxed) - before, u64::from(queried));
            assert_eq!(copies.hits.load(Relaxed), 1);
            assert_eq!(copies.ready.lock().unwrap().len(), 2);
            copies.release();
            assert!(copies.ready.lock().unwrap().is_empty());
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn allocation_queries_reuse_exact_descriptions_and_preserve_full_mip_chains() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::new(&gpu.device).unwrap();
        let make = |mips, flags| all.make(Shape::of(&words(3, 64, 64, 1, mips, 28, 1, flags))).unwrap();
        let full = make(0, TARGET);
        assert_eq!(full.title.mips, 7);
        let single = make(1, TARGET);
        assert_eq!(single.title.mips, 1);
        let other = make(1, UNORDERED);
        assert_eq!(all.cards.sizes.hits.load(Relaxed), 0);
        assert_eq!(make(0, TARGET).bytes(), full.bytes());
        assert_eq!(make(1, TARGET).bytes(), single.bytes());
        assert_eq!(make(1, UNORDERED).bytes(), other.bytes());
        assert_eq!(all.cards.sizes.hits.load(Relaxed), if super::super::files::stream_opt() { 3 } else { 0 });
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn cached_casts_preserve_the_entire_list_and_uav_exceptions() {
        for format in 0..=130 {
            for unordered in [false, true] {
                for clear in [false, true] {
                    assert_eq!(cast_formats(format, unordered, true, clear), cast_formats(format, unordered, false, clear));
                }
            }
        }
        assert!(!cast_formats(42, false, true, false).0.contains(&67));
        assert!(cast_formats(42, true, true, false).0.contains(&67));
    }

    #[test]
    fn retired_resources_and_twins_drop_on_the_configured_thread() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::new(&gpu.device).unwrap();
        let enabled = super::super::dlss_inputs::says("LARP_PC_TEX_ASYNC_DROP");
        assert_eq!(all.drops.is_some(), enabled);
        check_release(&gpu, all);
    }

    #[test]
    fn disabling_async_drop_releases_resources_in_frame() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::with_async_drop(&gpu.device, false).unwrap();
        assert!(all.drops.is_none());
        check_release(&gpu, all);
    }

    /// Observe the actual COM destruction, including the resources behind depth planes.
    pub(super) fn watch_release(resource: &ID3D12Resource, send: &Sender<ThreadId>) {
        unsafe extern "system" fn released(data: *mut std::ffi::c_void) {
            // SAFETY: the one-shot callback owns the registered sender.
            let send = unsafe { Box::from_raw(data.cast::<Sender<ThreadId>>()) };
            let _ = send.send(current().id());
        }
        let notifier = resource.cast::<ID3DDestructionNotifier>().unwrap();
        let data = Box::into_raw(Box::new(send.clone()));
        // SAFETY: the resource is live. Only a successful registration transfers the box.
        if let Err(why) = unsafe { notifier.RegisterDestructionCallback(Some(released), data.cast()) } {
            // SAFETY: registration failed, so no callback owns the box.
            drop(unsafe { Box::from_raw(data) });
            panic!("cannot watch texture destruction: {why}");
        }
    }

    fn check_release(gpu: &Gpu, all: Textures) {
        if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer");
        }
        let (send, seen) = channel();
        let shape = words(3, 64, 64, 1, 1, 40, 1, DEPTH | UNORDERED);
        for object in 1..=8 {
            let tex = all.of(object, &shape).unwrap();
            assert!(all.to_write(object, &tex));
            watch_release(&tex.resource, &send);
            watch_release(&tex.viewed(true, 0).unwrap(), &send);
            all.let_go(object, 0);
        }
        for _ in 1..FRAMES {
            all.frame();
        }
        assert!(seen.try_recv().is_err());
        assert!(all.given_up() > 0);
        all.frame();
        assert_eq!((all.given_up(), all.waiting.load(Relaxed)), (0, 0));
        let expected = if let Some(drops) = &all.drops {
            let worker = drops.worker.thread().id();
            assert_ne!(worker, current().id());
            drop(all); // Shutdown must finish the entire batch before returning.
            worker
        } else {
            current().id() // Rollback must have released everything before frame returned.
        };
        assert_eq!(seen.try_iter().collect::<Vec<_>>(), [expected; 16]);
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:?}");
    }

    #[test]
    fn a_full_release_queue_frees_locally_and_a_drain_finishes_queued_work() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::with_async_drop(&gpu.device, true).unwrap();
        let drops = all.drops.as_ref().unwrap();
        let worker = drops.worker.thread().id();
        // Park the worker on its reply. The third frame cannot fit behind the first two.
        let (pause, resume) = sync_channel(0);
        drops.send.send(Release::Drain(pause)).unwrap();
        let (send, seen) = channel();
        let shape = words(3, 64, 64, 1, 1, 28, 1, TARGET);
        for _ in 0..2 {
            let tex = all.make(Shape::of(&shape)).unwrap();
            watch_release(&tex.resource, &send);
            drops.send.send(Release::Resources(vec![(tex.resource, None, None)])).unwrap();
        }
        watch_release(&all.of(1, &shape).unwrap().resource, &send);
        all.let_go(1, 0);
        for _ in 0..FRAMES {
            all.frame();
        }
        assert_eq!(seen.try_iter().collect::<Vec<_>>(), [current().id()]);
        resume.recv_timeout(Duration::from_secs(5)).unwrap();
        drops.drain();
        assert_eq!(seen.try_iter().collect::<Vec<_>>(), [worker; 2]);
        drop(all);
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:?}");
    }

    #[test]
    fn a_release_during_the_room_check_needs_its_own_clearance() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Arc::new(Textures::new(&gpu.device).unwrap());
        let shape = words(3, 64, 64, 1, 1, 28, 1, TARGET);
        let first = all.of(1, &shape).unwrap();
        let second = all.of(2, &shape).unwrap();
        let (before, after) = (Arc::downgrade(&first), Arc::downgrade(&second));
        let (bytes, id) = (second.bytes(), first.id);
        drop((first, second));
        all.let_go(1, 0);
        let weak = Arc::downgrade(&all);
        all.on_want_of_room(Box::new(move |ids| {
            assert_eq!(ids, &HashSet::from([id]));
            weak.upgrade().unwrap().let_go(2, 0);
            Ok(())
        }));
        all.make_room_at(1);
        assert!(before.upgrade().is_none() && after.upgrade().is_some());
        assert_eq!((all.given_up(), all.waiting.load(Relaxed)), (bytes, bytes));
        for _ in 0..FRAMES - 1 {
            all.frame();
        }
        assert!(after.upgrade().is_some());
        all.frame();
        assert!(after.upgrade().is_none());
        assert_eq!((all.given_up(), all.waiting.load(Relaxed)), (0, 0));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn retired_twins_require_completed_lists_and_the_last_reference() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::new(&gpu.device).expect("textures");
        let shape = words(3, 128, 128, 1, 1, 40, 1, DEPTH | UNORDERED);
        let live = all.of(1, &shape).expect("live depth");
        let retired = all.of(2, &shape).expect("retired depth");
        let held = all.of(3, &shape).expect("held depth");
        assert!((1..).zip([&live, &retired, &held]).all(|(object, t)| all.to_write(object, t) && t.twins().is_some()));
        let gone = Arc::downgrade(&retired);
        let bytes = retired.bytes();
        all.let_go(2, 0);
        all.let_go(3, 0);
        drop(retired);
        let calls = Arc::new(AtomicU32::new(0));
        let count = calls.clone();
        let id = live.id;
        all.on_want_of_room(Box::new(move |ids| {
            assert!(!ids.contains(&id));
            match count.fetch_add(1, Relaxed) {
                0 => Err([1, 0]),
                1 => Err([0, 1]),
                _ => Ok(()),
            }
        }));
        for _ in 0..2 {
            all.make_room_at(bytes);
            all.make_room_at(bytes);
            assert_eq!(all.given_up(), bytes * 2);
            assert!(gone.upgrade().unwrap().twins().is_some());
            all.frame();
        }
        all.make_room_at(bytes);
        assert_eq!(calls.load(Relaxed), 3);
        assert!(gone.upgrade().is_none());
        assert_eq!((all.given_up(), all.waiting.load(Relaxed)), (held.bytes(), 0));
        assert!(held.twins().is_some() && Arc::ptr_eq(&all.get(1).unwrap(), &live));
        assert_eq!(all.bytes_there(), live.bytes());
        assert!(all.numbered(held.id).is_none());
        assert!(Arc::ptr_eq(&all.numbered(live.id).unwrap(), &live));
        for _ in 2..FRAMES {
            all.frame();
        }
        assert_eq!((all.given_up(), all.waiting.load(Relaxed)), (0, 0));
        assert!(held.twins().is_some());
    }

    #[test]
    fn a_description_reads_as_the_api_lays_it_out() {
        let d = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D,
            Alignment: 65536,
            Width: 64,
            Height: 32,
            DepthOrArraySize: 16,
            MipLevels: 3,
            Format: DXGI_FORMAT_R16G16B16A16_FLOAT,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        };
        // SAFETY: 56 bytes of plain data.
        let w: [u32; 14] = unsafe { std::mem::transmute(d) };
        let s = Shape::of(&w);
        assert_eq!((s.dimension, s.width, s.height, s.depth, s.mips, s.format, s.samples, s.flags), (4, 64, 32, 16, 3, 10, 1, 4));
        assert!(s.volume() && s.slices() == 1 && s.drawn());
    }

    /// While one thread makes a texture others find theirs, and the same one if they want it: the first in stays.
    #[test]
    fn nobody_waits_while_a_texture_is_made() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Arc::new(Textures::new(&gpu.device).expect("textures"));
        let born = Arc::new(Mutex::new(Vec::new()));
        let told = born.clone();
        all.on_birth(Box::new(move |object| told.lock().unwrap().push(object)));
        let shape = words(3, 64, 64, 1, 1, 10, 1, TARGET);
        let other = all.of(0x1000, &shape).unwrap();
        // (A lock held here would stop this thread for good.)
        let (find, seen) = (all.clone(), Arc::new(Mutex::new(None)));
        let first = seen.clone();
        MEANWHILE.set(Some(Box::new(move || {
            assert_eq!(find.get(0x1000).map(|t| t.id), Some(other.id));
            assert!(find.get(0x2000).is_none());
            *first.lock().unwrap() = find.of(0x2000, &shape);
        })));
        let mine = all.of(0x2000, &shape).unwrap();
        let first = seen.lock().unwrap().take().expect("made meanwhile");
        assert!(Arc::ptr_eq(&mine, &first) && Arc::ptr_eq(&mine, &all.get(0x2000).unwrap()));
        assert_eq!(*born.lock().unwrap(), [0x1000, 0x2000]);
        let c = &all.counts;
        assert_eq!([&c.made, &c.again, &c.released].map(|n| n.load(Relaxed)), [2, 0, 0]);
        // One of another shape is put in its place, and the one before goes with the frames.
        let next = all.of(0x2000, &words(3, 128, 64, 1, 1, 10, 1, TARGET)).unwrap();
        assert!(next.id != first.id && all.given_up() == first.bytes());
        assert!(all.numbered(first.id).is_none());
        all.released(0x2000, first.id);
        assert!(Arc::ptr_eq(&next, &all.numbered(next.id).unwrap()));
        assert_eq!(all.bytes_there(), next.bytes() + all.get(0x1000).unwrap().bytes());
        all.let_go(0x2000, 0);
        assert_eq!(all.bytes_there(), all.get(0x1000).unwrap().bytes());
        assert_eq!(all.given_up(), first.bytes() + next.bytes());
        assert!(all.numbered(next.id).is_none());
        assert_eq!([&c.made, &c.again].map(|n| n.load(Relaxed)), [3, 1]);
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    #[test]
    #[ignore = "Multi-thread RwLock contention benchmark, run with --release --ignored --nocapture"]
    fn bench_live_table_contention() {
        use std::hint::black_box;
        use std::sync::Barrier;

        const OBJECTS: usize = 512;
        const ROUNDS: usize = 7;

        // Identical cache-line-padded RwLock<Map<usize, u32>> geometry as LiveTable
        // so the benchmark runs without requiring a D3D12 device.
        #[repr(align(64))]
        struct BenchShard(RwLock<Map<usize, u32>>);
        struct BenchTable {
            shards: Box<[BenchShard]>,
        }
        impl BenchTable {
            fn new(sharded: bool) -> Self {
                let count = if sharded { 32 } else { 1 };
                let shards: Box<[BenchShard]> = (0..count).map(|_| BenchShard(RwLock::new(Map::default()))).collect();
                for i in 0..OBJECTS {
                    let obj = 0x1_0000 + i * 0x100;
                    let idx = (obj.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 59) & (shards.len() - 1);
                    shards[idx].0.write().unwrap().insert(obj, i as u32 + 1);
                }
                Self { shards }
            }
            #[inline]
            fn id_of(&self, object: usize) -> Option<u32> {
                let idx = (object.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 59) & (self.shards.len() - 1);
                self.shards[idx].0.read().unwrap_or_else(|e| e.into_inner()).get(&object).copied()
            }
        }

        for (threads, iters) in [(1usize, 1_000_000usize), (8, 500_000)] {
            for (label, mask) in [("uniform 512", OBJECTS - 1), ("hot 64", 63)] {
                let mut times = [[0.0f64; ROUNDS]; 2];
                for r in 0..ROUNDS {
                    for which in [r % 2, 1 - r % 2] {
                        let table = Arc::new(BenchTable::new(which == 1));
                        let barrier = Arc::new(Barrier::new(threads));
                        let handles: Vec<_> = (0..threads)
                            .map(|tid| {
                                let table = Arc::clone(&table);
                                let barrier = Arc::clone(&barrier);
                                std::thread::spawn(move || {
                                    barrier.wait();
                                    let start = Instant::now();
                                    let mut acc = 0u64;
                                    let mut state = (tid as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                                    for _ in 0..iters {
                                        state ^= state << 13;
                                        state ^= state >> 7;
                                        state ^= state << 17;
                                        let obj = 0x1_0000 + ((state as usize) & mask) * 0x100;
                                        if let Some(id) = table.id_of(black_box(obj)) {
                                            acc = acc.wrapping_add(u64::from(id));
                                        }
                                    }
                                    black_box(acc);
                                    start.elapsed().as_nanos() as f64 / iters as f64
                                })
                            })
                            .collect();
                        let max_ns = handles
                            .into_iter()
                            .map(|h| h.join().unwrap())
                            .fold(0.0f64, f64::max);
                        times[which][r] = max_ns;
                    }
                }
                for t in &mut times {
                    t.sort_unstable_by(f64::total_cmp);
                }
                let base = times[0][ROUNDS / 2];
                let sharded = times[1][ROUNDS / 2];
                println!(
                    "live_table [{threads}T | {label:11}]: 1-shard={base:>6.2} ns/op | 32-shard={sharded:>6.2} ns/op ({:.2}x)",
                    base / sharded,
                );
            }
        }
    }

    #[test]
    fn opt2_matches_lookup_replacement_and_address_reuse_with_and_without_the_index() {
        let Some(gpu) = Gpu::get() else { return };
        let run = |opt2, indexed: bool| {
            let mut all = Textures::new(&gpu.device).unwrap();
            all.opt2 = opt2;
            all.live.set_indexed(indexed);
            let address = 0x8000;
            let mut desc = words(3, 64, 32, 1, 0, 28, 1, TARGET);
            assert!(all.get(1).is_none() && all.fitting(1, &desc).is_none());
            let first = all.of(1, &desc).unwrap();
            desc[7] = 1 | first.title.mips << 16;
            assert!(Arc::ptr_eq(&first, &all.of(1, &desc).unwrap()));
            assert!(Arc::ptr_eq(&first, &all.fitting(1, &desc).unwrap()));
            all.made_at(address, 1);
            all.copied(address, 1);
            assert_eq!((all.target_at(address), all.copied_at(address)), (Some(1), Some(1)));
            assert_eq!((all.target_at(0), all.copied_at(0)), (None, None));
            desc[4] *= 2;
            let next = all.of(1, &desc).unwrap();
            all.released(1, first.id);
            assert_eq!(all.id_of(1), Some(next.id));
            assert!(all.numbered(first.id).is_none());
            assert!(Arc::ptr_eq(&next, &all.numbered(next.id).unwrap()));
            let other = all.of(2, &desc).unwrap();
            all.made_at(address, 2);
            all.copied(address, 2);
            all.let_go(1, address);
            assert_eq!((all.target_at(address), all.copied_at(address)), (Some(2), Some(2)));
            assert_eq!((all.bytes_there(), all.given_up()), (other.bytes(), first.bytes() + next.bytes()));
            desc[6] *= 2;
            assert!(all.fitting(2, &desc).is_none());
            assert_eq!(all.copied_at(address), None);
            all.let_go(2, address);
            assert_eq!(all.target_at(address), None);
            assert_eq!(all.bytes_there(), 0);
            (0..FRAMES).for_each(|_| all.frame());
            assert_eq!((all.given_up(), all.waiting.load(Relaxed)), (0, 0));
            let c = &all.counts;
            [&c.made, &c.released, &c.again, &c.failed].map(|n| n.load(Relaxed))
        };
        for indexed in [false, true] {
            assert_eq!(run(false, indexed), [3, 2, 2, 0]);
            assert_eq!(run(true, indexed), [3, 2, 2, 0]);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn row_lists_keep_last_write_order_and_in_place_retry_limits_in_both_modes() {
        use crate::render::resources::tests::plain;
        let Some(gpu) = Gpu::get() else { return };
        let mut desc = words(3, 33, 8, 1, 1, 28, 1, TARGET);
        desc[11] = 0x100;
        let memory = [0u8; 2048];
        let address = memory.as_ptr() as u64;
        for opt2 in [false, true] {
            let mut all = Textures::new(&gpu.device).unwrap();
            all.opt2 = opt2;
            let objects = std::array::from_fn(|_| plain(desc, address));
            let [a, b, c] = objects.map(|o| all.of(o, &desc).unwrap());
            let p = a.in_place.as_ref().unwrap();
            assert_eq!((p.rows.address, p.rows.footprint.RowPitch, p.rows.bytes), (address, 256, 2048));
            for _ in 0..InPlace::WAITS {
                assert!(p.waits());
            }
            assert!(!p.waits() && !p.waits());
            assert_eq!(p.again(1, true), [false, false]);
            assert_eq!(p.again(1, false), [true, true]);
            assert_eq!(p.again(2, true), [true, false]);
            assert_eq!(p.again(2, false), [true, false]);

            let ids = || all.written().iter().map(|t| t.id).collect::<Vec<_>>();
            let first = vec![a.clone(), b.clone(), c.clone()];
            let storage = first.as_ptr();
            all.wrote(first);
            if opt2 {
                assert_eq!(all.wrote.lock().unwrap().as_ptr(), storage);
            }
            all.wrote(vec![b.clone(), a.clone(), b.clone()]);
            assert_eq!(ids(), [c.id, a.id, b.id]);
            all.wrote(vec![a.clone(), b.clone(), a.clone()]);
            assert_eq!(ids(), [b.id, a.id]);
            all.once_more(&a);
            all.choose();
            assert!(!all.has_written());
            all.wrote(vec![a.clone(), c.clone()]);
            all.choose();
            assert_eq!(ids(), [c.id, a.id]);
            resources::nobody_has(objects[0]);
            p.copies.store(UNASKED, Relaxed);
            all.wrote(vec![a.clone(), b.clone()]);
            all.choose();
            assert_eq!(ids(), [b.id]);
            assert_eq!(p.owed.load(Relaxed), GRAPHICS);
            for o in objects {
                all.let_go(o, address);
                assert_eq!(crate::render::objects::tests::call!(o, 0x10), 0);
            }
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn writable_srgb_defaults_to_srgb_for_reading_and_rendering_and_plain_for_uavs() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::new(&gpu.device).unwrap();
        let enabled = super::super::dlss_inputs::says("LARP_PC_SRGB_DEFAULT_VIEW");
        for (srgb, plain) in [(29, 28), (91, 87)] {
            let mut t = all.make(Shape::of(&words(3, 32, 32, 1, 1, srgb, 1, TARGET | UNORDERED))).unwrap();
            let default = if enabled { srgb } else { plain };
            assert_eq!(t.view_format(0, false, 0), Some(default));
            assert_eq!(t.view_format(0, true, 0), Some(plain));
            assert_eq!(t.view(None, false).unwrap().0[0], default);
            assert_eq!(t.target_view(None, false).unwrap().0[0], default);
            assert_eq!(t.view_format(plain, false, 0), Some(plain));
            assert_eq!(t.view_format(srgb, true, 0), Some(plain));
            // Simulate the driver's allocation fallback for view-format resolution only.
            t.format = family(plain);
            t.casts = Cow::default();
            assert_eq!(t.view_format(0, false, 0), enabled.then_some(srgb));
            assert_eq!(t.view_format(0, true, 0), enabled.then_some(plain));
        }
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    fn unordered_only_srgb_keeps_a_typed_read_view_without_render_target_flags() {
        let Some(gpu) = Gpu::get() else { return };
        let mut all = Textures::new(&gpu.device).unwrap();
        let enabled = super::super::dlss_inputs::says("LARP_PC_SRGB_DEFAULT_VIEW");
        // SAFETY: the heap owns the slot until both descriptor writes finish.
        let heap: ID3D12DescriptorHeap = unsafe {
            gpu.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, ..Default::default()
            }).unwrap()
        };
        for opt2 in [false, true] {
            all.opt2 = opt2;
            let mut t = all.make(Shape::of(&words(3, 32, 32, 1, 1, 29, 1, UNORDERED))).unwrap();
            assert_eq!((t.format, t.flags), (28, UNORDERED));
            assert!(t.target_view(None, false).is_none());
            let (read, _) = t.view(None, false).unwrap();
            let (write, _) = t.view(None, true).unwrap();
            assert_eq!((read[0], write[0]), (if enabled { 29 } else { 28 }, 28));
            assert_eq!(t.view_format(28, false, 0), Some(28));
            assert_eq!(t.view_format(29, true, 0), Some(28));
            // SAFETY: typed views of the live resource in our CPU-only heap.
            unsafe {
                let at = heap.GetCPUDescriptorHandleForHeapStart();
                gpu.device.CreateShaderResourceView(&t.resource, Some(&as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&read)), at);
                gpu.device.CreateUnorderedAccessView(&t.resource, None, Some(&as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>(&write)), at);
            }
            // The typeless retry must select concrete views too.
            t.format = family(28);
            t.casts = Cow::default();
            assert_eq!(t.view_format(0, false, 0), enabled.then_some(29));
            assert_eq!(t.view_format(0, true, 0), enabled.then_some(28));
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Every kind of texture the game draws into, made on the card, with views of every kind made of it: the debug layer has no word
    /// against any (`TEQUILA_D3D_DEBUG=1`), and formats turn out as the views need them.
    #[test]
    fn textures_and_their_views_are_what_the_card_takes() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::new(&gpu.device).expect("textures");
        // SAFETY: heaps of our own; views of live textures.
        unsafe {
            let heap = |ty| -> D3D12_CPU_DESCRIPTOR_HANDLE {
                let h: ID3D12DescriptorHeap =
                    gpu.device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: ty, NumDescriptors: 1, ..Default::default() }).expect("heap");
                let at = h.GetCPUDescriptorHandleForHeapStart();
                std::mem::forget(h);
                at
            };
            let (views, targets, depths) = (heap(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV), heap(D3D12_DESCRIPTOR_HEAP_TYPE_RTV), heap(D3D12_DESCRIPTOR_HEAP_TYPE_DSV));
            let cases = [
                (words(3, 256, 256, 1, 1, 10, 1, TARGET | UNORDERED), "a half-float target shaders write"),
                (words(3, 256, 256, 1, 9, 29, 1, TARGET | UNORDERED), "an sRGB target shaders write"),
                (words(3, 256, 256, 1, 1, 91, 1, TARGET), "a BGRA sRGB target"),
                (words(3, 256, 256, 4, 1, 40, 1, DEPTH), "a depth array"),
                (words(3, 256, 256, 1, 1, 20, 1, DEPTH | UNORDERED), "depth with a stencil plane the title says shaders write"),
                (words(3, 256, 256, 1, 1, 55, 1, DEPTH), "16-bit depth"),
                (words(3, 128, 128, 6, 1, 53, 1, DEPTH | UNORDERED), "16-bit depth shaders write"),
                (words(3, 128, 128, 1, 1, 40, 1, DEPTH | UNORDERED), "32-bit depth shaders write"),
                (words(3, 256, 128, 1, 1, 118, 1, DEPTH | UNORDERED), "16-bit depth with stencil shaders write"),
                (words(3, 256, 256, 1, 1, 42, 1, UNORDERED), "whole numbers read as shared exponents"),
                (words(3, 256, 256, 1, 1, 67, 1, TARGET), "shared exponents rendered to"),
                (words(4, 64, 64, 64, 4, 10, 1, UNORDERED), "a volume"),
                (words(3, 256, 256, 6, 3, 26, 1, TARGET | UNORDERED), "a cube"),
                (words(3, 256, 256, 1, 1, 27, 1, TARGET | UNORDERED), "a typeless one"),
                (words(2, 256, 1, 1, 1, 41, 1, UNORDERED), "one dimension"),
                (words(3, 256, 256, 1, 1, 61, 1, TARGET | UNORDERED), "one channel of eight bits"),
                (words(3, 256, 256, 1, 1, 24, 1, TARGET | UNORDERED), "ten bits a channel"),
                (words(3, 256, 256, 1, 1, 10, 4, TARGET), "four samples"),
            ];
            for (n, (w, name)) in cases.iter().enumerate() {
                let t = all.of(0x1000 + n, w).unwrap_or_else(|| panic!("{name}: not made: {:?} {:?}", all.failed.lock().unwrap(), gpu.complaints()));
                assert!(Arc::ptr_eq(&t, &all.of(0x1000 + n, w).unwrap()), "{name}: made twice");
                // A view of everything needs a format where the texture has none itself.
                let typed = |w: &mut Option<[u32; 10]>, unordered: bool| {
                    if typeless(t.format) && !t.depth() {
                        let mut all = t.whole(unordered);
                        all[0] = 28;
                        *w = Some(all);
                    }
                };
                let mut asked = None;
                typed(&mut asked, false);
                let (d, _) = t.view(asked.as_ref(), false).unwrap_or_else(|| panic!("{name}: no shader view"));
                gpu.device.CreateShaderResourceView(&t.resource, Some(&as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&d)), views);
                for cast in t.casts.iter().copied() {
                    let mut asked = t.whole(false);
                    asked[0] = cast;
                    let (d, _) = t.view(Some(&asked), false).unwrap_or_else(|| panic!("{name}: no view as {cast}"));
                    gpu.device.CreateShaderResourceView(&t.resource, Some(&as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&d)), views);
                }
                if t.written() {
                    assert!(all.to_write(0x1000 + n, &t), "{name}");
                    let mut asked = None;
                    typed(&mut asked, true);
                    let (d, _) = t.view(asked.as_ref(), true).unwrap_or_else(|| panic!("{name}: no unordered view"));
                    gpu.device.CreateUnorderedAccessView(&t.viewed(true, 0).unwrap(), None, Some(&as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>(&d)), views);
                } else {
                    assert!(t.view(None, true).is_none(), "{name}");
                }
                if t.flags & TARGET != 0 {
                    let mut asked = None;
                    if t.format == 27 {
                        asked = Some([28, 4, 0, 0, 0, 0]);
                    }
                    let (d, _) = t.target_view(asked.as_ref(), false).unwrap_or_else(|| panic!("{name}: no target view"));
                    gpu.device.CreateRenderTargetView(&t.resource, Some(&as_desc::<D3D12_RENDER_TARGET_VIEW_DESC, 6>(&d)), targets);
                }
                if t.flags & DEPTH != 0 {
                    let (d, _) = t.target_view(None, true).unwrap_or_else(|| panic!("{name}: no depth view"));
                    gpu.device.CreateDepthStencilView(&t.resource, Some(&as_desc::<D3D12_DEPTH_STENCIL_VIEW_DESC, 6>(&d)), depths);
                }
                let said = gpu.complaints();
                assert!(said.is_empty(), "{name}: {:?} casts {:?}: {}", t.format, t.casts, said.join(" | "));
            }
            // The stencil plane, named by its format alone.
            let t = all.of(0x1004, &cases[4].0).unwrap();
            let mut stencil = t.whole(false);
            stencil[0] = 22;
            let (d, part) = t.view(Some(&stencil), false).expect("the stencil plane");
            assert_eq!((d[0], d[6], part.plane, t.planes), (22, 1, 1, 2));
            gpu.device.CreateShaderResourceView(&t.resource, Some(&as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&d)), views);
            // The engine's 16-bit depth with stencil: compute programs write its halves as 16-bit numbers and as bytes, others read the
            // stencil as bytes, in red.
            let (n, _) = cases.iter().enumerate().find(|(_, c)| c.0[8] == 118).expect("a case");
            let t = all.of(0x1000 + n, &cases[n].0).unwrap();
            for (asked, plane, is, dimension) in [
                (56, 0, 41, 4), (62, 1, 62, 4), (62, 0, 62, 4), (62, 1, 62, 5),
                // Depth and stencil named by format alone, including the console's 16-bit pair.
                (119, 0, 41, 4), (120, 0, 62, 4), (22, 0, 62, 5), (120, 1, 62, 5),
            ] {
                let asked = if dimension == 4 { [asked, 4, 0, plane, 0, 0, 0, 0, 0, 0] } else { [asked, 5, 0, 0, 1, plane, 0, 0, 0, 0] };
                let (d, part) = t.view(Some(&asked), true).expect("a half shaders write");
                assert_eq!((d[0], part.plane, d[if dimension == 4 { 3 } else { 5 }]), (is, u32::from(is == 62), 0), "{asked:?}");
                let of = t.viewed(true, part.plane).unwrap();
                assert_eq!(Some(&of), t.twins().unwrap().plane(u32::from(is == 62)));
                gpu.device.CreateUnorderedAccessView(&of, None, Some(&as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>(&d)), views);
            }
            let mut asked = t.whole(false);
            (asked[0], asked[6]) = (62, 1);
            let (d, part) = t.view(Some(&asked), false).expect("the stencil as bytes");
            assert_eq!((d[0], d[2] & 0xfff, d[6], part.plane), (22, 0o5441, 1, 1));
            gpu.device.CreateShaderResourceView(&t.resource, Some(&as_desc::<D3D12_SHADER_RESOURCE_VIEW_DESC, 10>(&d)), views);
            let said = gpu.complaints();
            assert!(said.is_empty(), "{}", said.join(" | "));
            gpu.device.GetDeviceRemovedReason().expect("every view was one the card takes");
        }
        // An address used again with another shape is another texture; a released one goes.
        let first = all.of(0x1000, &cases_first()).unwrap();
        let other = all.of(0x1000, &words(3, 128, 128, 1, 1, 10, 1, TARGET)).unwrap();
        assert_ne!(first.id, other.id);
        // (Word of the first one that comes late does not take the second away.)
        all.released(0x1000, first.id);
        assert_eq!(all.get(0x1000).map(|t| t.id), Some(other.id));
        all.released(0x1000, other.id);
        assert!(all.get(0x1000).is_none());
        assert_eq!((all.counts.again.load(Relaxed), all.counts.released.load(Relaxed), all.counts.failed.load(Relaxed)), (1, 1, 0));
        println!("{}", all.line());
    }

    /// The bytes of the card behind these, as the card says.
    fn taken(gpu: &Gpu, all: &[&ID3D12Resource]) -> u64 {
        // SAFETY: plain questions about live textures.
        all.iter().map(|r| unsafe { gpu.device.GetResourceAllocationInfo(0, &[r.GetDesc()]) }.SizeInBytes).sum()
    }

    /// Who is told of twins that come and go, and what was said.
    fn hears(all: &Textures) -> Arc<Mutex<Vec<usize>>> {
        let told = Arc::new(Mutex::new(Vec::new()));
        let says = told.clone();
        all.on_twins(Box::new(move |object| says.lock().unwrap().push(object)));
        told
    }

    const DEEP: [u32; 14] = [3, 0, 0, 0, 128, 0, 128, 1 | 1 << 16, 40, 1, 0, 0, DEPTH | UNORDERED, 0];

    #[test]
    fn the_switches_are_on_unless_somebody_says_otherwise() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::new(&gpu.device).unwrap();
        let says = super::super::dlss_inputs::says;
        assert_eq!((all.thrift.lazy, all.thrift.evict), (says("LARP_PC_LAZY_DEPTH_TWINS"), says("LARP_PC_IDLE_TEX_EVICT")));
    }

    /// A depth texture the title says shaders write takes no more than itself until they are to write it. Then its twins are there, once, and every
    /// book has their bytes once, until it is given up.
    #[test]
    fn twins_are_made_when_shaders_are_to_write_and_counted_once() {
        let Some(gpu) = Gpu::get() else { return };
        for indexed in [false, true] {
            for (shape, planes) in [(DEEP, 1), (words(3, 64, 64, 6, 1, 53, 1, DEPTH | UNORDERED), 1), (words(3, 256, 128, 1, 1, 118, 1, DEPTH | UNORDERED), 2)] {
                let mut all = Textures::thrifty(&gpu.device, true, true).unwrap();
                all.live.set_indexed(indexed);
                let told = hears(&all);
                let t = all.of(1, &shape).unwrap();
                let own = taken(&gpu, &[&t.resource]);
                let books = || [t.bytes(), all.bytes_there(), all.counts.bytes.load(Relaxed)];
                assert!(t.written() && t.has_beside() && t.twins().is_none() && t.viewed(true, 0).is_none());
                assert!(t.view(None, true).is_some(), "there is a view of it for writing, though nothing to write yet");
                assert_eq!((books(), all.counts.twins.load(Relaxed)), ([own; 3], 0));

                assert!(all.to_write(1, &t));
                let twins = t.twins().unwrap();
                let each: Vec<_> = twins.all().collect();
                assert_eq!((each.len(), twins.plane(0).is_some(), twins.plane(1).is_some(), twins.plane(2).is_some()), (planes, true, planes == 2, false));
                // SAFETY: a plain question about live textures.
                assert!(each.iter().all(|r| unsafe { r.GetDesc() }.Flags == D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS));
                let both = own + taken(&gpu, &each);
                assert!(both > own);
                assert_eq!(books(), [both; 3]);
                // Asked again nothing happens.
                assert!(all.to_write(1, &t) && Arc::ptr_eq(&twins, &t.twins().unwrap()));
                assert_eq!((books(), all.counts.twins.load(Relaxed), told.lock().unwrap().clone()), ([both; 3], 1, vec![1]));

                all.let_go(1, 0);
                assert_eq!((all.bytes_there(), all.given_up(), all.waiting.load(Relaxed), all.counts.given_up.load(Relaxed)), (0, both, both, both));
                (0..FRAMES).for_each(|_| all.frame());
                assert_eq!((all.given_up(), all.waiting.load(Relaxed)), (0, 0));
            }
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// `LARP_PC_LAZY_DEPTH_TWINS=0`: as it was before.
    #[test]
    fn without_the_first_switch_twins_come_with_their_texture() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::thrifty(&gpu.device, false, true).unwrap();
        let told = hears(&all);
        let t = all.of(1, &DEEP).unwrap();
        let twins = t.twins().expect("made with it");
        let both = taken(&gpu, &[&t.resource]) + taken(&gpu, &twins.all().collect::<Vec<_>>());
        assert_eq!([t.bytes(), all.bytes_there(), all.counts.bytes.load(Relaxed)], [both; 3]);
        assert!(all.to_write(1, &t) && Arc::ptr_eq(&twins, &t.twins().unwrap()));
        assert_eq!((all.counts.twins.load(Relaxed), told.lock().unwrap().len()), (1, 0));
        all.let_go(1, 0);
        assert_eq!((all.bytes_there(), all.given_up(), all.counts.given_up.load(Relaxed)), (0, both, both));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// What shaders write themselves has no twins, nor has a depth texture they do not write; and neither goes, however long nobody used it. One the
    /// title's processor reads in place stays where it is too.
    #[test]
    fn everything_else_has_no_twins_and_never_goes() {
        use crate::render::resources::tests::plain;
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::thrifty(&gpu.device, true, true).unwrap();
        let told = hears(&all);
        let memory = [0u8; 4096];
        let address = memory.as_ptr() as u64;
        let mut rows = words(3, 33, 8, 1, 1, 28, 1, TARGET | UNORDERED);
        rows[11] = 0x100;
        let read = plain(rows, address);
        let objects = [
            (1, words(3, 64, 64, 1, 1, 28, 1, TARGET), false),
            (2, words(3, 64, 64, 1, 1, 28, 1, UNORDERED), true),
            (3, words(3, 64, 64, 1, 1, 40, 1, DEPTH), false),
            (4, words(3, 64, 64, 1, 1, 40, 4, DEPTH), false),
            (read, rows, true),
        ];
        let made: Vec<_> = objects.iter().map(|(o, shape, _)| all.of(*o, shape).unwrap()).collect();
        assert!(made[4].in_place.is_some());
        for ((object, _, written), t) in objects.iter().zip(&made) {
            assert_eq!((all.to_write(*object, t), t.written(), t.has_beside(), t.twins().is_none()), (*written, *written, false, true));
        }
        // It was written, and the title has not got it yet.
        all.wrote(vec![made[4].clone()]);
        let before = all.bytes_there();
        for _ in 0..3 {
            all.starve(IDLE << (DOUBLED + 1));
        }
        assert!(objects.iter().zip(&made).all(|((o, ..), t)| Arc::ptr_eq(t, &all.get(*o).unwrap())));
        assert_eq!(all.written().iter().map(|t| t.id).collect::<Vec<_>>(), [made[4].id]);
        assert_eq!((all.bytes_there(), all.counts.given_up.load(Relaxed), told.lock().unwrap().len()), (before, 0, 0));
        all.let_go(read, address);
        assert_eq!(crate::render::objects::tests::call!(read, 0x10), 0);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Lists on several threads are to write the same one: it gets one pair, and nobody goes on before the views are told.
    #[test]
    fn many_who_want_twins_at_once_get_the_same() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::thrifty(&gpu.device, true, true).unwrap();
        let told = Arc::new(AtomicU32::new(0));
        let says = told.clone();
        all.on_twins(Box::new(move |_| {
            std::thread::sleep(Duration::from_millis(20));
            says.fetch_add(1, SeqCst);
        }));
        let t = all.of(1, &DEEP).unwrap();
        let start = std::sync::Barrier::new(4);
        let got: Vec<_> = std::thread::scope(|s| {
            let one = || {
                start.wait();
                assert!(all.to_write(1, &t));
                assert_eq!(told.load(SeqCst), 1, "the views know by now");
                t.twins().unwrap()
            };
            let threads: Vec<_> = (0..4).map(|_| s.spawn(one)).collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert!(got.iter().all(|g| Arc::ptr_eq(g, &got[0])));
        assert_eq!(all.counts.twins.load(Relaxed), 1);
        assert_eq!([all.bytes_there(), all.counts.bytes.load(Relaxed)], [t.bytes(); 2]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The engine gave the texture up, and its object may have another by now: whoever has the old one gets nothing to write, and no book changes
    /// but the one of what was asked for in all.
    #[test]
    fn a_texture_that_was_given_up_gets_no_twins() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::thrifty(&gpu.device, true, true).unwrap();
        let told = hears(&all);
        let old = all.of(1, &DEEP).unwrap();
        let own = old.bytes();
        all.let_go(1, 0);
        assert!(!all.to_write(1, &old) && old.twins().is_none());
        assert_eq!((all.bytes_there(), all.given_up(), all.waiting.load(Relaxed)), (0, own, own));
        let mut other = DEEP;
        other[4] *= 2;
        let new = all.of(1, &other).unwrap();
        assert!(!all.to_write(1, &old) && old.twins().is_none() && new.twins().is_none());
        assert_eq!((all.bytes_there(), all.given_up(), all.waiting.load(Relaxed)), (new.bytes(), own, own));
        assert_eq!((told.lock().unwrap().len(), all.counts.twins.load(Relaxed)), (0, 0));
        // All that was asked for is either there or given up.
        assert_eq!(all.counts.bytes.load(Relaxed) - all.counts.given_up.load(Relaxed), all.bytes_there());
        (0..FRAMES).for_each(|_| all.frame());
        assert_eq!((all.given_up(), all.waiting.load(Relaxed)), (0, 0));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// After twins could not be made nobody tries again in each draw, but later somebody does.
    #[test]
    fn twins_that_were_refused_are_asked_for_again_later() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::thrifty(&gpu.device, true, true).unwrap();
        let t = all.of(1, &DEEP).unwrap();
        all.frame.store(100, Relaxed);
        t.beside.as_ref().unwrap().refused.store(101, Relaxed);
        for now in [100, 100 + REFUSED - 1] {
            all.frame.store(now, Relaxed);
            assert!(!all.to_write(1, &t) && t.twins().is_none(), "in frame {now}");
        }
        all.frame.store(100 + REFUSED, Relaxed);
        assert!(all.to_write(1, &t) && t.twins().is_some());
        assert_eq!(t.beside.as_ref().unwrap().refused.load(Relaxed), 0);
    }

    /// Twins nobody wrote for long go when the card's memory is short, and only then. The depth texture stays, their memory waits for the frames
    /// that may still use it, and when shaders are to write it again there are others, which stay twice as long.
    #[test]
    fn idle_twins_go_when_memory_is_short_and_come_again() {
        let Some(gpu) = Gpu::get() else { return };
        for (indexed, async_drop) in [(false, false), (true, false), (true, true)] {
            let mut all = Textures::with_async_drop(&gpu.device, async_drop).unwrap();
            all.thrift = Thrift { lazy: true, evict: true };
            all.live.set_indexed(indexed);
            let told = hears(&all);
            let said = || std::mem::take(&mut *told.lock().unwrap());
            let at = |frame: u64, pressure| {
                all.frame.store(frame, Relaxed);
                all.trim(frame, pressure, u64::MAX);
            };
            let [a, b] = [1, 2].map(|o| all.of(o, &DEEP).unwrap());
            let own = a.bytes();
            assert!(all.to_write(1, &a));
            all.frame.store(LOOKS, Relaxed);
            assert!(all.to_write(2, &b));
            assert_eq!(said(), [1, 2]);
            let both = a.bytes();
            let (send, seen) = channel();
            watch_release(&a.viewed(true, 0).unwrap(), &send);

            // Too early, not short enough, between two looks.
            at(FIRST_IDLE - LOOKS, Pressure::Tight);
            at(FIRST_IDLE, Pressure::Normal);
            at(FIRST_IDLE, Pressure::Small);
            at(FIRST_IDLE + 1, Pressure::Tight);
            assert_eq!((said(), all.bytes_there()), (vec![], 2 * both));
            // The first one's go. Nobody wrote the other's for a little less.
            at(FIRST_IDLE, Pressure::Tight);
            assert_eq!(said(), [1]);
            assert!(a.twins().is_none() && b.twins().is_some() && Arc::ptr_eq(&a, &all.get(1).unwrap()));
            assert_eq!((a.bytes(), all.bytes_there(), all.counts.given_up.load(Relaxed)), (own, own + both, both - own));
            assert_eq!([&all.counts.twins_went, &all.counts.twins_went_bytes].map(|n| n.load(Relaxed)), [1, both - own]);
            assert_eq!((all.given_up(), all.waiting.load(Relaxed)), (0, 0), "that is of textures");
            // Lists on their way may still have views of them.
            (1..FRAMES).for_each(|_| all.frame());
            assert!(seen.try_recv().is_err());
            all.frame();
            assert!(seen.recv_timeout(Duration::from_secs(5)).is_ok());
            assert!(all.idle.lock().unwrap().is_empty());

            // Written again: others, made once.
            all.frame.store(2 * IDLE, Relaxed);
            assert!(all.to_write(1, &a) && all.to_write(1, &a) && all.to_write(2, &b));
            assert_eq!((said(), all.bytes_there(), all.counts.twins_again.load(Relaxed)), (vec![1], 2 * both, 1));
            // Recreated twins keep the original 2 * IDLE wait.
            at(3 * IDLE, Pressure::Tight);
            assert_eq!((said(), a.twins().is_some()), (vec![2], true));
            at(4 * IDLE - LOOKS, Pressure::Tight);
            assert!(a.twins().is_some());
            at(4 * IDLE, Pressure::Tight);
            assert_eq!((said(), all.bytes_there()), (vec![1], 2 * own));
            assert_eq!(all.counts.bytes.load(Relaxed) - all.counts.given_up.load(Relaxed), all.bytes_there());
            // It does not double for ever.
            let beside = a.beside.as_ref().unwrap();
            beside.went.store(40, Relaxed);
            assert!(all.to_write(1, &a) && !beside.is_idle(4 * IDLE + (IDLE << DOUBLED) - 1) && beside.is_idle(4 * IDLE + (IDLE << DOUBLED)));
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn twins_somebody_holds_stay_and_without_the_second_switch_all_do() {
        let Some(gpu) = Gpu::get() else { return };
        for evict in [true, false] {
            let all = Textures::thrifty(&gpu.device, true, evict).unwrap();
            let t = all.of(1, &DEEP).unwrap();
            assert!(all.to_write(1, &t));
            let before = all.bytes_there();
            // (A list being recorded names them in a barrier.)
            let held = t.twins();
            all.starve(IDLE);
            assert!(t.twins().is_some() && all.to_write(1, &t));
            drop(held);
            all.starve(IDLE);
            assert_eq!((t.twins().is_some(), all.bytes_there() == before), (!evict, !evict));
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Those go first that wait longest, and no more at a time than [`AT_ONCE`].
    #[test]
    fn the_longest_idle_twins_go_first_and_few_at_a_time() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::thrifty(&gpu.device, true, true).unwrap();
        let told = hears(&all);
        // (16-bit: 64 MiB each.)
        let large = words(3, 8192, 4096, 1, 1, 55, 1, DEPTH | UNORDERED);
        let made = [1, 2, 3].map(|o| all.of(o, &large));
        let [Some(a), Some(b), Some(c)] = made else { return };
        for (frame, object, t) in [(2, 1, &a), (0, 2, &b), (1, 3, &c)] {
            all.frame.store(frame, Relaxed);
            if !all.to_write(object, t) {
                return;
            }
        }
        assert!(a.twins().unwrap().bytes * 2 >= AT_ONCE);
        told.lock().unwrap().clear();
        all.starve(IDLE);
        assert_eq!(*told.lock().unwrap(), [2, 3]);
        all.starve(LOOKS);
        assert_eq!(*told.lock().unwrap(), [2, 3, 1]);
    }

    /// Twins come on one thread and go on another, again and again: in the end the books say what is there.
    #[test]
    fn the_books_hold_when_twins_come_and_go_at_once() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::thrifty(&gpu.device, true, true).unwrap();
        let told = hears(&all);
        let shape = words(3, 16, 16, 1, 1, 40, 1, DEPTH | UNORDERED);
        let some = [1, 2].map(|o| all.of(o, &shape).unwrap());
        let done = AtomicBool::new(false);
        std::thread::scope(|s| {
            let writers: Vec<_> = some.iter().zip(1..).map(|(t, o)| {
                let all = &all;
                s.spawn(move || (0..400).for_each(|_| assert!(all.to_write(o, t))))
            }).collect();
            s.spawn(|| {
                while !done.load(SeqCst) {
                    all.starve(IDLE << DOUBLED);
                    // (Of the frames only the twins' wait is meant here.)
                    all.idle.lock().unwrap().clear();
                }
            });
            writers.into_iter().for_each(|w| w.join().unwrap());
            done.store(true, SeqCst);
        });
        let c = &all.counts;
        let there: u64 = some.iter().map(|t| t.bytes()).sum();
        assert_eq!((all.bytes_there(), c.bytes.load(Relaxed) - c.given_up.load(Relaxed)), (there, there));
        assert_eq!(told.lock().unwrap().len() as u64, c.twins.load(Relaxed) + c.twins_went.load(Relaxed));
        let have = some.iter().filter(|t| t.twins().is_some()).count() as u64;
        assert_eq!(c.twins.load(Relaxed) - c.twins_went.load(Relaxed), have);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// A texture was given up, its frames passed, and somebody still has it. It is in the report, and when memory is short its holders are asked to
    /// let it go: once, and not before they had their time.
    #[test]
    fn what_outlives_its_frames_is_known_and_let_go_when_memory_is_short() {
        let Some(gpu) = Gpu::get() else { return };
        for evict in [true, false] {
            let all = Textures::thrifty(&gpu.device, true, evict).unwrap();
            let asked = Arc::new(Mutex::new(Vec::new()));
            let says = asked.clone();
            all.on_outlived(Box::new(move |these| {
                says.lock().unwrap().extend(these.iter().copied());
                3
            }));
            let [had, free] = [1, 2].map(|o| all.of(o, &DEEP).unwrap());
            let id = had.id;
            all.let_go(1, 0);
            all.let_go(2, 0);
            drop(free);
            assert_eq!(all.held.lock().unwrap().len(), 0);
            (0..FRAMES).for_each(|_| all.frame());
            assert_eq!(all.held.lock().unwrap().iter().map(|h| h.id).collect::<Vec<_>>(), if evict { vec![id] } else { vec![] });
            assert!(all.line().contains(&format!("{} given up are held yet with", u32::from(evict))), "{}", all.line());
            // Not for long yet; and as long as there is memory they may keep it.
            all.starve(1);
            all.trim(100 * LOOKS, Pressure::Normal, u64::MAX);
            assert!(asked.lock().unwrap().is_empty());
            all.starve(HELD);
            all.starve(HELD);
            assert_eq!((asked.lock().unwrap().clone(), all.counts.outlived.load(Relaxed)), if evict { (vec![id], 3) } else { (vec![], 0) });
            drop(had);
            all.starve(LOOKS);
            assert!(all.held.lock().unwrap().is_empty());
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn the_report_tells_of_twins() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::thrifty(&gpu.device, true, true).unwrap();
        let shape = words(3, 1024, 1024, 1, 1, 40, 1, DEPTH | UNORDERED);
        let [a, _b] = [1, 2].map(|o| all.of(o, &shape).unwrap());
        let says = |what: &str| assert!(all.line().contains(what), "{what}: {}", all.line());
        says("0 extra planes");
        says("twins: 0 of 2 depth ones shaders may write have theirs, twins_mib 0 (0 made again, 0 refused; 0 evicted with 0 MiB, 0 MiB of them on their way)");
        assert!(all.to_write(1, &a));
        let mib = a.twins().unwrap().bytes >> 20;
        assert!(mib >= 4);
        says("1 extra planes");
        says(&format!("twins: 1 of 2 depth ones shaders may write have theirs, twins_mib {mib} ("));
        all.starve(IDLE);
        says(&format!("twins: 0 of 2 depth ones shaders may write have theirs, twins_mib 0 (0 made again, 0 refused; 1 evicted with {mib} MiB, {mib} MiB of them on their way)"));
        assert!(all.to_write(1, &a));
        (0..FRAMES).for_each(|_| all.frame());
        says(&format!("twins_mib {mib} (1 made again, 0 refused; 1 evicted with {mib} MiB, 0 MiB of them on their way)"));
    }

    #[test]
    fn only_large_targets_of_a_running_game_may_be_given_back() {
        let shape = |width, height, depth, flags| Shape::of(&words(3, width, height, depth, 1, 28, 1, flags));
        let large = shape(3840, 2160, 1, TARGET);
        for flags in [TARGET, DEPTH, UNORDERED] {
            assert!(may_rest(&shape(3840, 2160, 1, flags), false, REST_START));
        }
        assert!(!may_rest(&large, false, REST_START - 1), "made while the game started");
        assert!(!may_rest(&large, true, REST_START), "in place");
        for other in [shape(3839, 2160, 1, TARGET), shape(3840, 2159, 1, TARGET), shape(4096, 4096, 1, TARGET), shape(3840, 2160, 2, TARGET), shape(3840, 2160, 1, 0)] {
            assert!(!may_rest(&other, false, REST_START), "{other:?}");
        }
        assert!(asked_to_rest(Some("1")) && asked_to_rest(Some("on")) && asked_to_rest(Some(" true ")));
        assert!(!asked_to_rest(None) && !asked_to_rest(Some("")) && !asked_to_rest(Some("0")) && !asked_to_rest(Some(" 0 ")));
        assert_eq!(cold_mode_of(None, true), ColdMode::Auto);
        assert_eq!(cold_mode_of(None, false), ColdMode::Off);
        assert_eq!(cold_mode_of(Some("always"), false), ColdMode::Always);
        assert_eq!(cold_mode_of(Some("0"), true), ColdMode::Off);
        assert_eq!(cold_base_rest(true, Pressure::Normal), COLD_REST_TIGHT);
        assert_eq!(cold_base_rest(true, Pressure::Tight), COLD_REST_TIGHT_PRESSURE);
        assert_eq!(cold_base_rest(false, Pressure::Normal), COLD_REST_ROOMY);
        assert_eq!(cold_base_rest(false, Pressure::Tight), COLD_REST_ROOMY_PRESSURE);
    }

    /// A target of 4 MiB of the console's alias pool.
    fn pooled(all: &Textures, object: usize) -> Arc<Tex> {
        all.mark_alias_object_for_test(object);
        all.of(object, &words(3, 1024, 1024, 1, 1, 28, 1, TARGET)).unwrap()
    }

    fn wanting(excess: u64, last_resort: bool) -> Sweep {
        Sweep { cap_bytes: 64 << 20, excess, batch: COLD_BATCH_TARGETS_URGENT, last_resort }
    }

    #[test]
    fn a_small_shortfall_does_not_evict_every_cold_target() {
        let Some(gpu) = Gpu::get() else { return };
        if cold_mode() == ColdMode::Off {
            return;
        }
        let all = Textures::new(&gpu.device).unwrap();
        for object in 1..=4 {
            pooled(&all, object);
        }
        all.advance_play_frame(COLD_REST_ROOMY);
        let sweep = |excess| all.sweep_cold(false, Pressure::Tight, wanting(excess, true));
        assert_eq!(sweep(0), 0);
        sweep(1 << 20);
        assert_eq!(all.counts.cold_evicted.load(Relaxed), 1);
        sweep(u64::MAX);
        assert_eq!(all.counts.cold_evicted.load(Relaxed), 4);
    }

    #[test]
    fn a_target_that_came_back_rests_longer_and_goes_last() {
        let Some(gpu) = Gpu::get() else { return };
        if cold_mode() == ColdMode::Off {
            return;
        }
        let all = Textures::new(&gpu.device).unwrap();
        let sweep = |excess, last_resort| all.sweep_cold(false, Pressure::Normal, wanting(excess, last_resort));
        pooled(&all, 1);
        all.advance_play_frame(COLD_REST_ROOMY);
        assert!(sweep(1, false) > 0);
        // Back at once: pinned.
        let returned = pooled(&all, 1).id;
        assert_eq!(all.counts.cold_pinned.load(Relaxed), 1);
        all.advance_play_frame(2 * COLD_REST_ROOMY - 1);
        assert_eq!(sweep(u64::MAX, true), 0, "not before twice the rest");
        let other = pooled(&all, 2).id;
        all.advance_play_frame(2 * COLD_REST_ROOMY);
        // What never came back covers the shortfall by itself.
        assert!(sweep(1, true) > 0);
        assert!(all.still(1, returned) && !all.still(2, other));
        assert_eq!(sweep(1, false), 0);
        assert!(sweep(1, true) > 0 && !all.still(1, returned));
    }

    #[test]
    fn large_targets_and_depth_textures_are_raised() {
        let Some(gpu) = Gpu::get() else { return };
        let all = Textures::new(&gpu.device).unwrap();
        let raised = |object, width, flags, format| {
            let before = KEPT_TARGETS.get();
            all.of(object, &words(3, width, width, 1, 1, format, 1, flags)).unwrap();
            KEPT_TARGETS.get() - before
        };
        let on = u32::from(crate::render::dlss_inputs::says("LARP_PC_RT_RESIDENCY_PRIORITY"));
        assert_eq!(raised(1, 2048, TARGET, 28), on);
        assert_eq!(raised(2, 2048, DEPTH, 40), on);
        assert_eq!(raised(3, 64, TARGET, 28), 0);
        assert_eq!(raised(4, 2048, UNORDERED, 28), 0);
    }

    fn cases_first() -> [u32; 14] {
        words(3, 256, 256, 1, 1, 10, 1, TARGET | UNORDERED)
    }
}
