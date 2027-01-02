//! The layouts of our textures in the list being recorded, and the barriers between its commands (`docs/PC_RENDER.md`, "Barriers").
//!
//! The rule that keeps lists independent of each other: every texture is at **home** when a list begins and when it ends. Home is good for
//! reading and copying, so only three things leave it: what shaders write, targets, and depth. It is `COMMON`, which is good for that on any
//! queue; but AMD's cards unpack the whole of a target or of depth on its way there. Where there is no queue but the graphics queue, those rest
//! in its own `DIRECT_QUEUE_COMMON` ([`Tex::near`]), and are in `COMMON` only for work that says its own barriers ([`Tracker::open`]).
//! These are enhanced texture barriers. Even a read-only depth layout persists across executions, and several lists
//! can share one execution. Only changes still pending can be unwound without a barrier. The global wait covers buffers too.
//!
//! * What shaders write is what the engine says: its barriers, and its note of the first state it wants a texture in in a segment
//!   ([`Tracker::state`]). That is remembered over the ends of our lists ([`Tracker::enter`]).
//! * A target is one as long as it is bound ([`Tracker::bind`]): the next draw into something else, a dispatch or a copy takes it back to
//!   what the engine said of it. So the engine's own barriers for its targets are not needed, and neither is its book-keeping of them.
//!
//! Between two draws or dispatches of the engine's, what is waited for is what the engine says ([`super::waits`]). Around commands of our own it is
//! everything in front ([`Tracker::memory`]). On an idle card that costs 1 us either way; where there is work, a wait for everything keeps the card
//! from doing side by side what has nothing to do with each other. What does count too is that a texture's barrier says
//! exactly what is done in the layout it is written in ([`Layout::uses`]): "anything by anybody" on both sides took 2.6 us instead of a half
//! (measured in `barriers_cost.rs`), and there are some hundred in a frame.
use std::sync::Arc;

use windows::Win32::Graphics::Direct3D12::*;

use super::alias;
use super::decode::Part;
use super::fast::Map;
use super::textures::{Tex, Twins};
use super::waits::{Dirty, Wait, Waits};

/// A layout a texture of ours can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub(crate) enum Layout {
    /// Read by anybody, and copied from and into.
    Home,
    /// The same, for whoever takes a texture in `COMMON` and no other layout.
    Open,
    /// Shaders write it.
    Written,
    Target,
    Depth,
    /// Depth that is tested against and may be read by shaders at the same time.
    DepthRead,
}

impl Layout {
    /// `near`: [`Tex::near`].
    fn api(self, near: bool) -> D3D12_BARRIER_LAYOUT {
        match self {
            Layout::Home if near => D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON,
            Layout::Home | Layout::Open => D3D12_BARRIER_LAYOUT_COMMON,
            Layout::Written => D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
            Layout::Target => D3D12_BARRIER_LAYOUT_RENDER_TARGET,
            Layout::Depth => D3D12_BARRIER_LAYOUT_DEPTH_STENCIL_WRITE,
            Layout::DepthRead => D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_GENERIC_READ,
        }
    }

    /// Who does something with a texture in this layout, and what.
    fn uses(self) -> (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS) {
        match self {
            Layout::Home | Layout::Open => (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON),
            Layout::Written => (
                D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_ALL_SHADING.0 | D3D12_BARRIER_SYNC_CLEAR_UNORDERED_ACCESS_VIEW.0),
                D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
            ),
            Layout::Target => (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET),
            Layout::Depth => (D3D12_BARRIER_SYNC_DEPTH_STENCIL, D3D12_BARRIER_ACCESS_DEPTH_STENCIL_WRITE),
            Layout::DepthRead => (
                D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_DEPTH_STENCIL.0 | D3D12_BARRIER_SYNC_ALL_SHADING.0),
                D3D12_BARRIER_ACCESS(D3D12_BARRIER_ACCESS_DEPTH_STENCIL_READ.0 | D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0),
            ),
        }
    }
}

/// A part of a texture: levels, slices and planes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Range {
    pub(crate) mips: [u32; 2],
    pub(crate) slices: [u32; 2],
    pub(crate) planes: [u32; 2],
}

/// `[mips, slices, planes]` of a texture.
fn shape(tex: &Tex) -> [u32; 3] {
    [tex.title.mips.max(1), tex.title.slices(), tex.planes.max(1)]
}

impl Range {
    pub(crate) fn whole(tex: &Tex) -> Range {
        let [m, s, p] = shape(tex);
        Range { mips: [0, m], slices: [0, s], planes: [0, p] }
    }

    /// The engine's short form of a part (`+0x4dbe170`): first level, plane and slice; their numbers; the texture's levels, or everything.
    pub(crate) fn of_engine(words: [u16; 3], tex: &Tex) -> Range {
        if words[2] >= 0xf000 {
            return Range::whole(tex);
        }
        let [first, count, _] = words.map(u32::from);
        Range { mips: [first & 0xf, count & 0xf], slices: [first >> 5, count >> 5], planes: [first >> 4 & 1, 1 + (count >> 4 & 1)] }.within(tex)
    }

    /// A barrier's `D3D12_BARRIER_SUBRESOURCE_RANGE`.
    pub(crate) fn of_barrier(sub: [u32; 6], tex: &Tex) -> Range {
        let [mips, slices, _] = shape(tex);
        if sub[1] != 0 {
            return Range { mips: [sub[0], sub[1]], slices: [sub[2], sub[3]], planes: [sub[4], sub[5]] }.within(tex);
        }
        if sub[0] == u32::MAX {
            return Range::whole(tex);
        }
        Range::one(sub[0], mips, slices).within(tex)
    }

    /// The subresource of number `n`.
    pub(crate) fn one(n: u32, mips: u32, slices: u32) -> Range {
        Range { mips: [n % mips, 1], slices: [n / mips % slices, 1], planes: [n / (mips * slices), 1] }
    }

    /// What a target view names, of plane `plane`.
    pub(crate) fn of_part(part: &Part, plane: u32) -> Range {
        Range { mips: [part.first_mip, part.mips], slices: [part.first_slice, part.slices], planes: [plane, 1] }
    }

    fn within(self, tex: &Tex) -> Range {
        let cut = |[first, count]: [u32; 2], of: u32| {
            let first = first.min(of);
            [first, count.min(of - first)]
        };
        let [m, s, p] = shape(tex);
        Range { mips: cut(self.mips, m), slices: cut(self.slices, s), planes: cut(self.planes, p) }
    }

    /// The numbers of its subresources in a texture of `mips` levels and `slices` slices.
    fn each(self, mips: u32, slices: u32) -> impl Iterator<Item = usize> {
        let run = |[first, count]: [u32; 2]| first..first + count;
        run(self.planes).flat_map(move |p| run(self.slices).flat_map(move |s| run(self.mips).map(move |m| (m + mips * (s + slices * p)) as usize)))
    }

    fn api(self) -> D3D12_BARRIER_SUBRESOURCE_RANGE {
        D3D12_BARRIER_SUBRESOURCE_RANGE {
            IndexOrFirstMipLevel: self.mips[0],
            NumMipLevels: self.mips[1],
            FirstArraySlice: self.slices[0],
            NumArraySlices: self.slices[1],
            FirstPlane: self.planes[0],
            NumPlanes: self.planes[1],
        }
    }
}

/// `LARP_PC_LAYOUTS_CPU_OPT=0`: layouts are always kept on the heap, and [`Tracker::written`] always looks at every texture.
fn cpu_opt() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_LAYOUTS_CPU_OPT"))
}

/// `LARP_PC_LAYOUTS_OPT2=0`: what changes a texture several times before a command is given to the card step by step ([`Tracker::settle`]).
fn opt2() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_LAYOUTS_OPT2"))
}

fn barriers_in_place_word(said: Option<&str>, legacy: Option<&str>) -> bool {
    let chosen = said.map(str::trim).filter(|v| !v.is_empty()).or_else(|| legacy.map(str::trim).filter(|v| !v.is_empty()));
    super::dlss_inputs::unless_off(chosen)
}

/// `LARP_PC_BARRIERS_IN_PLACE=0`: layout arrays and global barrier groups take heap storage on every state and tracker again.
pub(super) fn barriers_in_place() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        barriers_in_place_word(
            std::env::var("LARP_PC_BARRIERS_IN_PLACE").ok().as_deref(),
            std::env::var("LARP_PC_RENDER_BARRIERS_IN_PLACE").ok().as_deref(),
        )
    })
}

#[derive(Clone, Copy)]
struct InPlace(bool);

impl Default for InPlace {
    fn default() -> Self {
        Self(cpu_opt() && barriers_in_place())
    }
}

/// `LARP_PC_BARRIER_V2=0` restores the original transfer, list-end and overlap paths.
pub(super) fn barrier_v2() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_BARRIER_V2"))
}

/// The most subresources whose layouts are kept without an allocation: as many as fit where the pointer to more would be. That is a whole chain
/// of levels.
const FEW: usize = 22;
const _: () = assert!(size_of::<Layouts>() == 24);

/// A layout for each subresource of a texture. The states are made anew in every segment, so the usual ones must not cost an allocation.
enum Layouts {
    Few { all: [Layout; FEW], count: u8 },
    Many(Box<[Layout]>),
}

impl Layouts {
    /// `count` subresources at home.
    fn home(count: usize, inline: bool) -> Self {
        if inline && count <= FEW {
            Layouts::Few { all: [Layout::Home; FEW], count: count as u8 }
        } else {
            Layouts::Many(vec![Layout::Home; count].into())
        }
    }

    #[cfg(test)]
    fn is_heap(&self) -> bool {
        matches!(self, Layouts::Many(_))
    }
}

impl std::ops::Deref for Layouts {
    type Target = [Layout];
    #[inline]
    fn deref(&self) -> &[Layout] {
        match self {
            Layouts::Few { all, count } => &all[..usize::from(*count)],
            Layouts::Many(all) => all,
        }
    }
}

impl std::ops::DerefMut for Layouts {
    #[inline]
    fn deref_mut(&mut self) -> &mut [Layout] {
        match self {
            Layouts::Few { all, count } => &mut all[..usize::from(*count)],
            Layouts::Many(all) => all,
        }
    }
}

struct State {
    tex: Arc<Tex>,
    /// What shaders write in its place, from the moment the engine says that they do. Barriers name them, so nobody takes them away until the state goes.
    twins: Option<Arc<Twins>>,
    /// Of each subresource: the layout it has, and the one the engine said.
    now: Layouts,
    want: Layouts,
    /// The list being recorded may write it.
    wrote: bool,
    /// For [`super::overlap`]: the list being recorded had it in a layout for writing, and in the one for a test against it.
    drawn: bool,
    tested: bool,
    /// What the segment did with it first ([`alias`]).
    first: First,
}

/// How a segment began with a texture: what it holds counts where it was read before it was written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum First {
    #[default]
    Nothing,
    Read,
    Wrote,
}

impl State {
    /// Everything at home, nothing done to it yet.
    fn new(tex: &Arc<Tex>, in_place: InPlace) -> Self {
        let n = shape(tex).iter().product::<u32>() as usize;
        let home = || Layouts::home(n, in_place.0);
        State { tex: tex.clone(), twins: None, now: home(), want: home(), wrote: false, drawn: false, tested: false, first: First::Nothing }
    }

    /// The first change of it away from home in a segment reaches the list. Whether it begins its turn in memory it shares ([`alias::activation`]).
    /// `elsewhere`: on another queue than the graphics queue.
    fn begins(&mut self, to: Layout, elsewhere: bool) -> bool {
        if !matches!(to, Layout::Target | Layout::Depth | Layout::Written) {
            self.first = First::Read;
            return false;
        }
        let blank = std::mem::replace(&mut self.first, First::Wrote) == First::Nothing && !elsewhere;
        let now = alias::now();
        self.tex.watch.begins(now);
        let turn = self.tex.shares.as_ref().map(|shares| shares.slot.turn(self.tex.id, now));
        if !blank {
            self.tex.stays_alone();
        }
        blank && turn == Some(alias::Turn::Discards)
    }

    fn marks(&mut self, layout: Layout) {
        self.drawn |= matches!(layout, Layout::Written | Layout::Target | Layout::Depth);
        self.tested |= layout == Layout::DepthRead;
    }

    #[inline]
    fn track(&mut self, layout: Layout, in_place_wrote: &mut bool) {
        let wrote = !matches!(layout, Layout::Home | Layout::Open);
        self.wrote |= wrote;
        if wrote {
            self.tex.watch.writes();
        }
        *in_place_wrote |= wrote && self.tex.in_place.is_some();
        self.marks(layout);
    }
}

/// A bound target: the texture, its part and the layout it must have.
#[derive(Clone)]
pub(crate) struct Bound {
    pub(crate) tex: Arc<Tex>,
    pub(crate) range: Range,
    pub(crate) layout: Layout,
}

impl Bound {
    /// For people.
    pub(crate) fn says(&self) -> String {
        format!("tex{}:{:?}", self.tex.id, self.layout)
    }

    /// What is the same of it in every session: width, height, format, and what is done with it.
    pub(crate) fn shape(&self) -> (u64, u32, u32, Layout) {
        let title = &self.tex.title;
        (title.width, title.height, title.format, self.layout)
    }
}

/// One texture barrier to come. Of a depth texture whose twins shaders write ([`State::twins`]), [`Layout::Written`] is the twins': the texture
/// itself is at home meanwhile, and the texels go to the other side when that one is next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    resource: usize,
    /// [`Tex::near`]. (Its twins are not.)
    near: bool,
    id: u32,
    /// What shaders write in place of each of its planes (0: the texture has none such, or none so far).
    twins: [usize; 2],
    /// The levels and slices there are.
    of: [u32; 2],
    from: Layout,
    to: Layout,
    /// `None`: all of it.
    range: Option<Range>,
    /// Of these planes the texels stay behind: whoever writes the twins next writes them all over ([`Tracker::does`]).
    anew: [bool; 2],
    /// Restoring a UAV from home at list entry or after a visit. No user has consumed it yet.
    restored: bool,
    /// DENY_SHADER_RESOURCE textures cannot be named for shader reads even at home.
    sampled: bool,
    /// Processor-visible writes can trigger a readback before the next shader.
    in_place: bool,
}

/// What a dispatch does to a plane of a depth texture whose twins shaders write.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Writes {
    #[default]
    Nothing,
    /// It writes some of it.
    Some,
    /// Every texel of it, whatever was there.
    All,
}

/// `LARP_PC_RENDER_HAND_ALL=1`: every copy is made that the title's barriers alone would ask for.
pub(crate) fn knows() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PC_RENDER_HAND_ALL").is_ok_and(|v| v.trim() == "1")) && !super::sides::before("depth")
}

/// The title's programs that are known to do less to a depth texture than its barriers leave open: the entries of their table 1 that show one, and how
/// many texels each way a group writes all over (0: not all). One that lays out what the lights need writes every texel of both planes; one that sorts
/// water writes some of the depth plane; one that makes the depth as large as the screen writes all of that.
pub(crate) fn known(program: u64) -> Option<(&'static [u32], u32)> {
    match program {
        0xf0c9_1b4d_2578_f5bf => Some((&[2, 6], 8)),
        0xbad0_1f53_f532_48e5 => Some((&[5], 0)),
        0x53bf_43a0_abcc_da0e => Some((&[1], 8)),
        _ => None,
    }
}

/// The texture barriers to come. Those of one batch go into one call, in no order; what changes a part a second time waits for the next.
#[derive(Clone, Default)]
struct Pending {
    v2: bool,
    /// LARP_PC_BARRIER_OPT=0 keeps the original scan, range packing and UAV deferral.
    optimize: bool,
    /// Conservative membership filter for the borrowed resource pointers in changes.
    /// Removals can leave bits set. Only a miss lets us skip the overlap scan.
    resources: u64,
    changes: Vec<Change>,
    /// Where the last batch begins, and those before it.
    batch: usize,
    before: Vec<usize>,
    /// The textures with more than one change.
    again: Vec<u32>,
}

/// Puts what takes a texture of `mips` levels and `slices` slices from one set of layouts to another into as few parts as neighbours allow: each
/// subresource that changes is in one of them, no other is in any.
fn parts([mips, slices]: [u32; 2], was: &[Layout], then: impl Fn(usize) -> Layout, pack: bool, mut put: impl FnMut(Layout, Layout, Option<Range>)) {
    let step = |i: usize| (was[i], then(i));
    let first = step(0);
    if (1..was.len()).all(|i| step(i) == first) {
        if first.0 != first.1 {
            put(first.0, first.1, None);
        }
        return;
    }
    // Combine neighbouring mips, and consecutive slices with identical mip layouts.
    // Never span a hole, a different layout on either side or a plane boundary.
    let of_plane = (mips * slices) as usize;
    for plane in 0..was.len() / of_plane {
        let at = |s: u32, m: u32| step(plane * of_plane + (s * mips + m) as usize);
        let mut s = 0;
        while s < slices {
            let mut end = s + 1;
            while end < slices && (0..mips).all(|m| at(end, m) == at(s, m)) {
                end += 1;
            }
            let mut m = 0;
            while m < mips {
                let (from, to) = at(s, m);
                let start = m;
                m += 1;
                while m < mips && at(s, m) == (from, to) {
                    m += 1;
                }
                if from != to {
                    let mut until = end;
                    if pack && slices > 1 && mips > 1 {
                        // Neighbouring slices can agree on this run alone. Require both edges
                        // to match so only its first slice emits it, with no overlaps or holes.
                        let same = |slice| {
                            (start == 0 || at(slice, start - 1) != (from, to))
                                && (m == mips || at(slice, m) != (from, to))
                                && (start..m).all(|i| at(slice, i) == (from, to))
                        };
                        if s > 0 && same(s - 1) {
                            continue;
                        }
                        while until < slices && same(until) {
                            until += 1;
                        }
                    }
                    put(from, to, Some(Range { mips: [start, m - start], slices: [s, until - s], planes: [plane as u32, 1] }));
                }
            }
            s = end;
        }
    }
}

impl Pending {
    fn clear(&mut self) {
        self.resources = 0;
        self.batch = 0;
        self.changes.clear();
        self.before.clear();
        self.again.clear();
    }

    /// Record the pointer and report only a definite miss. Match push's resource identity
    /// even if two IDs name one resource. High product bits mix aligned COM addresses.
    #[inline]
    fn note_resource(&mut self, resource: usize) -> bool {
        if !self.optimize {
            return false;
        }
        let bit = 1u64 << ((resource as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 58);
        let absent = self.resources & bit == 0;
        self.resources |= bit;
        absent
    }

    /// Mark only newly appended restores. If turn folded into an older change,
    /// leave its original ordering in place (in particular for engine first uses).
    fn restores_since(&mut self, start: usize) {
        for c in self.changes.iter_mut().skip(start) {
            c.restored = c.twins[0] == 0 && c.from == Layout::Home && c.to == Layout::Written;
        }
    }

    /// At list end, undo only unissued changes, newest batch first. No command has used these
    /// intermediate layouts. A twin may have a copy between barriers, so keep that sequence intact.
    fn unwind(&mut self, states: &mut Map<u32, State>) -> bool {
        if self.changes.iter().any(|c| c.twins[0] != 0) {
            return false;
        }
        for c in self.changes.iter().rev() {
            let Some(state) = states.get_mut(&c.id) else {
                tracing::warn!(texture = c.id, "PC renderer: missing texture state while unwinding pending barriers");
                continue;
            };
            c.undo(state);
        }
        self.clear();
        true
    }

    /// After unwind, every subresource is visited once, in its actual layout. The resulting
    /// ranges are disjoint by construction, so they can all share the final batch.
    fn home(&mut self, state: &mut State) {
        let [mips, slices, _] = shape(&state.tex);
        parts([mips, slices], &state.now, |_| Layout::Home, self.optimize, |from, to, range| {
            let c = Change::new(state, from, to, range);
            self.note_resource(c.resource);
            self.changes.push(c);
        });
        state.now.fill(Layout::Home);
    }

    /// `true`: two changes of a part took each other back, but what was written between must still be seen.
    fn push(&mut self, c: Change) -> bool {
        if self.note_resource(c.resource) {
            self.changes.push(c);
            return false;
        }
        let (mut again, mut met) = (false, None);
        for (i, o) in self.changes.iter().enumerate().filter(|(_, o)| o.resource == c.resource) {
            again = true;
            if i >= self.batch && o.meets(&c) {
                met = Some(i);
                break;
            }
        }
        if let Some(i) = met {
            if self.changes[i].range == c.range {
                debug_assert_eq!(self.changes[i].to, c.from);
                self.changes[i].to = c.to;
                // (They may have come between the two.)
                if c.twins[0] != 0 {
                    self.changes[i].twins = c.twins;
                }
                if self.changes[i].from == c.to {
                    self.changes.swap_remove(i);
                    return true;
                }
                return false;
            }
            self.before.push(self.batch);
            self.batch = self.changes.len();
        }
        if again && !self.again.contains(&c.id) {
            self.again.push(c.id);
        }
        self.changes.push(c);
        false
    }
}

/// One texture barrier.
fn barrier(resource: usize, near: bool, from: Layout, to: Layout, range: Option<Range>) -> D3D12_TEXTURE_BARRIER {
    let ((before, wrote), (after, does)) = (from.uses(), to.uses());
    D3D12_TEXTURE_BARRIER {
        SyncBefore: before,
        SyncAfter: after,
        AccessBefore: wrote,
        AccessAfter: does,
        LayoutBefore: from.api(near),
        LayoutAfter: to.api(near),
        // SAFETY: the texture's own pointer, which its state keeps alive; it is only lent (nothing counts it).
        pResource: unsafe { std::mem::transmute::<usize, std::mem::ManuallyDrop<Option<ID3D12Resource>>>(resource) },
        Subresources: range.map_or(D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() }, Range::api),
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    }
}

/// One call's barriers: these waits, and these layouts change.
fn put(
    list: &ID3D12GraphicsCommandList7,
    waits: &Waits,
    globals: &mut Vec<D3D12_GLOBAL_BARRIER>,
    textures: &[D3D12_TEXTURE_BARRIER],
    in_place: InPlace,
) -> bool {
    if waits.none() && textures.is_empty() {
        return false;
    }
    #[cfg(test)]
    tests::put(waits, textures);
    let mut groups = [D3D12_BARRIER_GROUP::default(); 2];
    let mut stack = [D3D12_GLOBAL_BARRIER::default(); super::waits::MOST];
    let mut n = 0;
    if !waits.none() {
        let (ptr, len) = if in_place.0 {
            let mut many = 0;
            for (to, wait) in stack.iter_mut().zip(waits.api()) {
                *to = wait;
                many += 1;
            }
            (stack.as_ptr(), many as u32)
        } else {
            globals.clear();
            globals.extend(waits.api());
            (globals.as_ptr(), globals.len() as u32)
        };
        groups[n] = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_GLOBAL,
            NumBarriers: len,
            Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: ptr },
        };
        n += 1;
    }
    if !textures.is_empty() {
        groups[n] = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_TEXTURE,
            NumBarriers: textures.len() as u32,
            Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: textures.as_ptr() },
        };
        n += 1;
    }
    if n != 0 {
        // SAFETY: the arrays live for the call, the textures in the tracker's states.
        unsafe { list.Barrier(&groups[..n]) };
    }
    n != 0
}

/// For a list that has no [`Tracker`]: `tex`, which is at home, goes to `COMMON` for work that takes it in no other layout, or (`open`: `false`) home again.
pub(crate) fn lay_open(list: &ID3D12GraphicsCommandList7, tex: &Tex, open: bool) {
    if !tex.near {
        return;
    }
    let (from, to) = if open { (Layout::Home, Layout::Open) } else { (Layout::Open, Layout::Home) };
    let mut globals = Vec::new();
    put(
        list,
        &Waits::default(),
        &mut globals,
        &[barrier(windows::core::Interface::as_raw(&tex.resource) as usize, true, from, to, None)],
        InPlace(true),
    );
}

/// Copies the parts of a texture whose twins take over, or give back.
fn hand_over(list: &ID3D12GraphicsCommandList7, c: &Change) {
    let [mips, slices] = c.of;
    for i in c.parts().each(mips, slices) {
        let (plane, of_plane) = (i as u32 / (mips * slices), i as u32 % (mips * slices));
        let place = |resource: usize, part: u32| D3D12_TEXTURE_COPY_LOCATION {
            // SAFETY: as in [`barrier`].
            pResource: unsafe { std::mem::transmute::<usize, std::mem::ManuallyDrop<Option<ID3D12Resource>>>(resource) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: part },
        };
        if c.is_anew(plane) {
            continue;
        }
        // (A twin has the one plane it stands for.)
        let (own, twin) = (place(c.resource, i as u32), place(c.twins[plane as usize], of_plane));
        let (to, from) = if c.to == Layout::Written { (twin, own) } else { (own, twin) };
        // SAFETY: a plane and a texture of the same shape and family, both at home.
        unsafe { list.CopyTextureRegion(&to, 0, 0, 0, &from, None) };
    }
}

impl Change {
    fn new(state: &State, from: Layout, to: Layout, range: Option<Range>) -> Self {
        let tex = &state.tex;
        let [mips, slices, _] = shape(tex);
        Self {
            id: tex.id,
            resource: windows::core::Interface::as_raw(&tex.resource) as usize,
            near: tex.near,
            twins: [0, 1].map(|p| state.twins.as_ref().and_then(|t| t.plane(p)).map_or(0, |t| windows::core::Interface::as_raw(t) as usize)),
            of: [mips, slices],
            from, to, range,
            anew: [false; 2],
            restored: false,
            sampled: tex.flags & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0 as u32 == 0,
            in_place: tex.in_place.is_some(),
        }
    }

    /// The state is as if it had not been asked for. (What came after it must be undone already.)
    fn undo(&self, state: &mut State) {
        if let Some(range) = self.range {
            for i in range.each(self.of[0], self.of[1]) {
                debug_assert_eq!(state.now[i], self.to);
                state.now[i] = self.from;
            }
        } else {
            debug_assert!(state.now.iter().all(|&l| l == self.to));
            state.now.fill(self.from);
        }
    }

    /// COMMON on our textures permits shader reads and both copy accesses. A list is *not* an
    /// ExecuteCommandLists boundary (Submission::flush batches them), so NONE/NO_ACCESS would be
    /// wrong even on the last return. Keep SyncBefore broad at Home to cover any preceding
    /// SyncAfter, including transitions outside the tracker. The global wait also covers buffers.
    fn ordinary(&self, scope_home: bool) -> D3D12_TEXTURE_BARRIER {
        let mut b = barrier(self.resource, self.near, self.from, self.to, self.range);
        if scope_home && self.sampled {
            let access = D3D12_BARRIER_ACCESS(D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0 | D3D12_BARRIER_ACCESS_COPY_SOURCE.0 | D3D12_BARRIER_ACCESS_COPY_DEST.0);
            if self.from == Layout::Home {
                b.AccessBefore = access;
            }
            if self.to == Layout::Home {
                b.SyncAfter = D3D12_BARRIER_SYNC(D3D12_BARRIER_SYNC_ALL_SHADING.0 | D3D12_BARRIER_SYNC_COPY.0);
                b.AccessAfter = access;
            }
        }
        b
    }

    /// It hands the texels to the twins or back.
    fn hands_over(&self) -> bool {
        self.twins[0] != 0 && (self.from == Layout::Written) != (self.to == Layout::Written)
    }

    /// Of this plane nothing is copied.
    fn is_anew(&self, plane: u32) -> bool {
        self.to == Layout::Written && self.anew[plane as usize]
    }

    /// It copies something.
    fn copies(&self) -> bool {
        let [first, count] = self.parts().planes;
        self.hands_over() && !(first..first + count).all(|p| self.is_anew(p))
    }

    /// The part it is of, of a texture with twins.
    fn parts(&self) -> Range {
        let planes = 1 + u32::from(self.twins[1] != 0);
        self.range.unwrap_or(Range { mips: [0, self.of[0]], slices: [0, self.of[1]], planes: [0, planes] })
    }

    /// The barriers of the twins for its part.
    fn of_twins(&self, from: Layout, to: Layout) -> impl Iterator<Item = D3D12_TEXTURE_BARRIER> {
        let (twins, of, parts) = (self.twins, self.range, self.parts());
        (parts.planes[0]..parts.planes[0] + parts.planes[1])
            .map(move |plane| barrier(twins[plane as usize], false, from, to, of.map(|r| Range { planes: [0, 1], ..r })))
    }

    /// Whether the two have a subresource in common (of the same texture).
    fn meets(&self, other: &Change) -> bool {
        let (Some(a), Some(b)) = (self.range, other.range) else { return true };
        let runs = [(a.mips, b.mips), (a.slices, b.slices), (a.planes, b.planes)];
        runs.iter().all(|(x, y)| x[0] < y[0] + y[1] && y[0] < x[0] + x[1])
    }
}

/// Since the start (one recorder's).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Counts {
    pub(crate) emitted: u64,
    pub(crate) textures: u64,
    pub(crate) entered: u64,
    /// Parts of depth textures copied to what shaders write, or back.
    pub(crate) handed: u64,
}

/// Enough to end a split if the engine discards its continuation. Keep the layouts together so a normal split
/// needs no allocation per texture. The pending changes borrow the resources kept here.
#[derive(Default)]
pub(crate) struct Split {
    elide: bool,
    dense: bool,
    in_place: InPlace,
    textures: Vec<(Arc<Tex>, Option<Arc<Twins>>)>,
    now: Vec<Layout>,
    pending: Pending,
}

impl Split {
    pub(crate) fn finish(&self, list: &ID3D12GraphicsCommandList7) {
        let mut t = Tracker { elide: self.elide, dense: self.dense, in_place: self.in_place, pending: self.pending.clone(), ..Default::default() };
        let mut now = &self.now[..];
        for (tex, twins) in &self.textures {
            let state = t.entry(tex);
            state.twins.clone_from(twins);
            let (these, rest) = now.split_at(state.now.len());
            state.now.copy_from_slice(these);
            now = rest;
        }
        t.leave();
        t.emit(list);
    }
}

/// See the module. One for each context.
#[derive(Default)]
pub(crate) struct Tracker {
    lighting: bool,
    elide: bool,
    /// Each part of a texture changes once in front of a command ([`Self::settle`]).
    dense: bool,
    in_place: InPlace,
    scope_home: bool,
    dirty: Dirty,
    /// Incremented by clears and copies, which can interrupt a draw sequence.
    pub(super) transfers: u64,
    defer_uavs: bool,
    states: Map<u32, State>,
    /// One of the states with [`Tex::in_place`] may have `wrote` set. While it is not so, [`Self::written`] has nothing to look for.
    in_place_wrote: bool,
    bound: Vec<Bound>,
    /// The bound targets are in their layouts.
    settled: bool,
    pending: Pending,
    // Reuse backing storage across commands and lists. The texture pointers are borrowed only during emission.
    before: Vec<D3D12_TEXTURE_BARRIER>,
    after: Vec<D3D12_TEXTURE_BARRIER>,
    globals: Vec<D3D12_GLOBAL_BARRIER>,
    /// Textures whose turn begins in memory they share.
    turns: Vec<D3D12_TEXTURE_BARRIER>,
    /// [`alias::enabled`], and the lists are not for the graphics queue.
    shares: bool,
    elsewhere: bool,
    delayed: Vec<Change>,
    last: Vec<Layout>,
    /// Ordinary UAVs still at Home. A list of clears/copies need never enter
    /// them. Keep actual layouts in State::now, including over a split.
    sleeping: Vec<u32>,
    /// What was written before must be seen by what comes: these waits.
    waits: Waits,
    /// The list before ended in the middle of its segment and left everything as it was: the next one goes on from there.
    carried: bool,
    /// Something was put into the list being recorded.
    emitted: bool,
    /// Textures with a plane that is not where the title said, because the dispatch before did nothing to it ([`Self::does`]).
    behind: Vec<u32>,
    pub(crate) counts: Counts,
}

impl Tracker {
    /// Compute lists return UAVs to COMMON before bring_rows, even when the engine splits a list.
    pub(crate) fn recording(compute_queue: bool) -> Self {
        let elide = super::dlss_inputs::says("LARP_PC_LAYOUT_ELIDE");
        Self {
            lighting: super::dlss_inputs::says("LARP_PC_LIGHTING_OPT"),
            pending: Pending { v2: barrier_v2(), optimize: super::dlss_inputs::says("LARP_PC_BARRIER_OPT"), ..Pending::default() },
            elide,
            dense: opt2(),
            in_place: InPlace::default(),
            scope_home: !compute_queue && super::waits::home_scope() && super::waits::exact(),
            defer_uavs: elide && !compute_queue && super::dlss_inputs::says("LARP_PC_RENDER_DEFER_UAVS"),
            shares: alias::enabled(),
            elsewhere: compute_queue,
            ..Self::default()
        }
    }

    /// Change a uniform range at once. On a mixed whole texture we can also
    /// pack the disjoint runs directly if no earlier change needs resolving.
    fn turn(pending: &mut Pending, waits: &mut Waits, in_place_wrote: &mut bool, state: &mut State, range: Range, to: impl Fn(&State, usize) -> Layout) {
        if pending.optimize && state.now.len() == 1 && range == Range::whole(&state.tex) {
            let target = to(state, 0);
            let from = std::mem::replace(&mut state.now[0], target);
            state.track(target, in_place_wrote);
            if from != target && pending.push(Change::new(state, from, target, None)) {
                waits.all();
            }
            return;
        }
        let [mips, slices, _] = shape(&state.tex);
        let mut each = range.each(mips, slices);
        let Some(first) = each.next() else { return };
        let (from, target) = (state.now[first], to(state, first));
        let alike = each.all(|i| state.now[i] == from && to(state, i) == target);
        if alike {
            state.track(target, in_place_wrote);
            if from != target {
                let whole = range == Range::whole(&state.tex);
                let change = Change::new(state, from, target, (!whole).then_some(range));
                if pending.push(change) {
                    waits.all();
                }
                range.each(mips, slices).for_each(|i| state.now[i] = target);
            }
            return;
        }
        if pending.optimize && state.twins.is_none() && range == Range::whole(&state.tex) {
            let resource = windows::core::Interface::as_raw(&state.tex.resource) as usize;
            if pending.note_resource(resource) || !pending.changes.iter().any(|c| c.resource == resource) {
                // Especially at list entry: avoid expanding a mip chain into individual
                // changes, scanning each against the others, then undoing it in settle().
                parts([mips, slices], &state.now, |i| to(state, i), true, |from, to, range| {
                    pending.changes.push(Change::new(state, from, to, range));
                });
                for i in 0..state.now.len() {
                    let target = to(state, i);
                    state.track(target, in_place_wrote);
                    state.now[i] = target;
                }
                return;
            }
        }
        for i in range.each(mips, slices) {
            let (from, to) = (state.now[i], to(state, i));
            state.track(to, in_place_wrote);
            if from != to {
                let range = Some(Range::one(i as u32, mips, slices));
                if pending.push(Change::new(state, from, to, range)) {
                    waits.all();
                }
                state.now[i] = to;
            }
        }
    }

    fn entry(&mut self, tex: &Arc<Tex>) -> &mut State {
        let in_place = self.in_place;
        self.states.entry(tex.id).or_insert_with(|| State::new(tex, in_place))
    }

    /// The engine says how a part of a texture is used from here on: shaders write it, or not. `now`: the change is due (a list of ours is
    /// being recorded, and it is no target the part becomes, which binding it sees to).
    #[inline]
    pub(crate) fn state(&mut self, tex: &Arc<Tex>, range: Range, written: bool, now: bool) {
        // Lighting begins with hundreds of first reads before the first write.
        // No texture can have left Home or be bound without an entry.
        if self.lighting && !written && self.states.is_empty() {
            return;
        }
        self.set_state(tex, range, written, now);
    }

    fn set_state(&mut self, tex: &Arc<Tex>, range: Range, written: bool, now: bool) {
        // (A depth texture without anything for them to write stays what it is: the card has no layout for that.)
        let twins = if written { tex.twins() } else { None };
        let to = if written && tex.written() && (twins.is_some() || !tex.has_beside()) { Layout::Written } else { Layout::Home };
        let state = if to == Layout::Home {
            // What never left home need not be told to stay there.
            let Some(state) = self.states.get_mut(&tex.id) else { return };
            state
        } else {
            let in_place = self.in_place;
            let state = self.states.entry(tex.id).or_insert_with(|| State::new(tex, in_place));
            debug_assert!(state.twins.as_ref().zip(twins.as_ref()).is_none_or(|(a, b)| Arc::ptr_eq(a, b)), "they went while somebody held them");
            if state.twins.is_none() {
                state.twins = twins;
            }
            state
        };
        let whole = self.lighting && range == Range::whole(tex);
        if whole {
            state.want.fill(to);
        } else {
            let [mips, slices, _] = shape(tex);
            range.each(mips, slices).for_each(|i| state.want[i] = to);
        }
        if now && whole && state.now.len() == 1 {
            // No range walks for the common single-level UAV. Even an unchanged
            // layout must register this list's writes for readback and overlap.
            let from = std::mem::replace(&mut state.now[0], to);
            state.track(to, &mut self.in_place_wrote);
            if from != to && self.pending.push(Change::new(state, from, to, None)) {
                self.waits.all();
            }
        } else if now {
            Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, range, |_, _| to);
        }
        if self.bound.iter().any(|b| b.tex.id == tex.id) {
            self.settled = false;
        }
    }

    /// The dispatch that comes next does this to the planes of a texture with twins, and nothing more. What it writes all over is not brought to the
    /// twin first, and a plane it leaves alone stays where it is, until something else comes ([`Self::others`]).
    pub(crate) fn does(&mut self, tex: &Tex, does: [Writes; 2]) {
        let Some(state) = self.states.get_mut(&tex.id) else { return };
        if shape(tex)[..2] != [1, 1] || state.twins.is_none() {
            return;
        }
        let resource = windows::core::Interface::as_raw(&tex.resource) as usize;
        let mut of_it = self.pending.changes.iter_mut().filter(|c| c.resource == resource);
        // (More than one: it went to and fro since the last command. Then it is as the title says.)
        let (Some(c), None) = (of_it.next(), of_it.next()) else { return };
        if c.to != Layout::Written || !c.hands_over() {
            return;
        }
        let [first, count] = c.parts().planes;
        c.anew = does.map(|d| d == Writes::All);
        if count == 2
            && let Some(left) = (first..first + count).find(|&p| does[p as usize] == Writes::Nothing)
            && does[1 - left as usize] != Writes::Nothing
        {
            c.range = Some(Range { mips: [0, 1], slices: [0, 1], planes: [1 - left, 1] });
            state.now[left as usize] = c.from;
            self.behind.push(tex.id);
        }
    }

    /// Something else comes next: planes that stayed behind go where the title said.
    #[inline]
    pub(crate) fn others(&mut self) {
        if !self.behind.is_empty() {
            self.catch_up();
        }
    }

    #[cold]
    fn catch_up(&mut self) {
        for id in self.behind.drain(..) {
            let Some(state) = self.states.get_mut(&id).filter(|_| !self.bound.iter().any(|b| b.tex.id == id)) else { continue };
            for i in 0..state.now.len() {
                if state.want[i] == Layout::Written && state.now[i] != Layout::Written {
                    Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, Range::one(i as u32, 1, 1), |_, _| Layout::Written);
                }
            }
        }
    }

    /// What was written before is seen by what comes, whatever either is.
    pub(crate) fn memory(&mut self) {
        // Includes opaque passes, query resolves, AS work and external callbacks.
        self.dirty.unknown = true;
        self.waits.all();
    }

    /// The engine says what waits for what.
    pub(crate) fn wait(&mut self, w: Wait) {
        if w == Wait::COPIED {
            self.dirty.copied();
        }
        self.waits.add(w);
    }

    #[inline]
    pub(super) fn shaders(&mut self, graphics: bool, vertices: bool, indices: bool, indirect: bool, plan: &super::plan::Plan) {
        if !self.scope_home || self.dirty.unknown {
            return;
        }
        // Bindless tables can name UAVs too. A shader can read an AS without
        // writing any texture, so keep those accesses independently.
        let rays = plan.stages.iter().any(|s| !s.structures.is_empty());
        let uav = rays || plan.system.is_some() || plan.stages.iter().any(|s| !s.root_uavs.is_empty() || !s.uavs.is_empty() || s.pool.is_some());
        self.dirty.shaders(graphics, vertices, indices, indirect, uav, rays);
    }

    pub(super) fn cut_arguments(&mut self) {
        self.dirty.shaders(false, false, false, false, true, false);
    }

    #[inline]
    pub(super) fn targets_settled(&self) -> bool {
        self.settled
    }

    /// The next draw's targets. (Told again for every draw: nothing to do as long as they are the same and nothing moved them.)
    pub(crate) fn bind(&mut self, targets: &[Bound]) {
        let same = self.bound.len() == targets.len()
            && self.bound.iter().zip(targets).all(|(a, b)| a.tex.id == b.tex.id && a.range == b.range && a.layout == b.layout);
        if same && self.settled {
            return;
        }
        if !same {
            // What is no target any more goes back; what stays one keeps its layout.
            let mut before = std::mem::take(&mut self.bound);
            for b in before.iter().filter(|b| !targets.iter().any(|t| t.tex.id == b.tex.id && t.range == b.range)) {
                self.back(b);
            }
            if self.in_place.0 {
                before.clear();
            } else {
                before = Vec::new();
            }
            before.extend_from_slice(targets);
            self.bound = before;
        }
        let in_place = self.in_place;
        for b in targets {
            let state = self.states.entry(b.tex.id).or_insert_with(|| State::new(&b.tex, in_place));
            Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, b.range, |_, _| b.layout);
        }
        self.settled = true;
    }

    /// Nothing is drawn into for now: targets go back to what the engine said of them.
    #[cfg(test)]
    pub(crate) fn unbind(&mut self) {
        for b in std::mem::take(&mut self.bound) {
            self.back(&b);
        }
        self.settled = false;
    }

    fn back(&mut self, b: &Bound) {
        if let Some(state) = self.states.get_mut(&b.tex.id) {
            Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, b.range, |s, i| s.want[i]);
        }
    }

    /// A command of ours (a copy) takes the part at home; [`Self::after_visit`] says that it is over.
    pub(crate) fn visit(&mut self, tex: &Arc<Tex>, range: Range) {
        // (Which way it is copied is not said here.)
        tex.watch.writes();
        if let Some(state) = self.states.get_mut(&tex.id) {
            Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, range, |_, _| Layout::Home);
        }
    }

    /// Work that says itself what it does with a texture finds all of it in `COMMON`; [`Self::after_visit`] says that it is over.
    pub(crate) fn open(&mut self, tex: &Arc<Tex>) {
        tex.watch.writes();
        // (Nobody knows for how long others read it.)
        tex.stays_alone();
        let whole = Range::whole(tex);
        if !tex.near {
            return self.visit(tex, whole);
        }
        let state = self.states.entry(tex.id).or_insert_with(|| State::new(tex, self.in_place));
        Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, whole, |_, _| Layout::Open);
    }

    /// What was at home for a command goes back to what the engine said.
    pub(crate) fn after_visit(&mut self, tex: &Arc<Tex>, range: Range) {
        if let Some(state) = self.states.get_mut(&tex.id) {
            let start = self.pending.changes.len();
            Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, range, |s, i| s.want[i]);
            if self.pending.optimize && self.defer_uavs && state.tex.in_place.is_none() {
                self.pending.restores_since(start);
            }
        }
        if self.bound.iter().any(|b| b.tex.id == tex.id) {
            self.settled = false;
        }
    }

    /// The list being recorded copies something into the texture.
    pub(crate) fn wrote(&mut self, tex: &Arc<Tex>) {
        if self.shares && self.states.get(&tex.id).is_none_or(|state| state.first != First::Wrote) {
            // (At home no turn begins.)
            tex.stays_alone();
        }
        if tex.in_place.is_some() {
            self.entry(tex).wrote = true;
            self.in_place_wrote = true;
        }
    }

    /// The textures the list may have written so far (since this was last asked) that the title's processor reads in place ([`Tex::in_place`]).
    pub(crate) fn written(&mut self) -> Vec<Arc<Tex>> {
        debug_assert!(self.in_place_wrote || !self.states.values().any(|s| s.wrote && s.tex.in_place.is_some()));
        if !std::mem::take(&mut self.in_place_wrote) && cpu_opt() {
            return Vec::new();
        }
        let read = |s: &mut State| (std::mem::take(&mut s.wrote) && s.tex.in_place.is_some()).then(|| s.tex.clone());
        self.states.values_mut().filter_map(read).collect()
    }

    /// For callers that have no separate shader-use notification.
    pub(crate) fn enter(&mut self, waited: bool) {
        self.begin_list(waited, false);
    }

    /// The recorder calls restore_uavs before the first possible shader user.
    pub(super) fn open_list(&mut self, waited: bool) {
        if self.scope_home && self.defer_uavs && waited {
            self.begin_list(true, true);
        } else {
            self.enter(waited);
        }
    }

    /// A list begins with the segment's requested layouts. A preceding
    /// release covers earlier accesses on this queue when waited is true.
    fn begin_list(&mut self, waited: bool, lazy: bool) {
        self.emitted = false;
        self.settled = false;
        if self.carried {
            for state in self.states.values_mut() {
                for i in 0..state.now.len() {
                    state.marks(state.now[i]);
                }
            }
            return;
        }
        self.dirty = Dirty::default();
        if !waited {
            self.waits.all();
        }
        debug_assert!(self.pending.changes.is_empty() && self.sleeping.is_empty());
        for state in self.states.values_mut() {
            if state.want.iter().any(|w| *w != Layout::Home) {
                if lazy && state.twins.is_none() && state.tex.in_place.is_none() {
                    self.sleeping.push(state.tex.id);
                    continue;
                }
                self.counts.entered += 1;
                let whole = Range::whole(&state.tex);
                Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, whole, |s, i| s.want[i]);
            }
        }
        if self.defer_uavs {
            self.pending.restores_since(0);
        }
    }

    /// A barrier before the first shader may already have cancelled the request
    /// or changed some mips. Leave active targets alone until back() unbinds them.
    #[inline]
    pub(super) fn restore_uavs(&mut self) {
        if self.sleeping.is_empty() {
            return;
        }
        let start = self.pending.changes.len();
        for id in self.sleeping.drain(..) {
            let Some(state) = self.states.get_mut(&id) else {
                tracing::warn!(texture = id, "PC renderer: missing texture state while restoring a deferred UAV");
                continue;
            };
            if state.now.iter().zip(state.want.iter()).any(|(&now, &want)| now == Layout::Home && want == Layout::Written) {
                self.counts.entered += 1;
                Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, Range::whole(&state.tex), |s, i| {
                    if s.now[i] == Layout::Home { s.want[i] } else { s.now[i] }
                });
            }
        }
        // The draw or dispatch that woke these UAVs may itself be skipped.
        if self.pending.optimize && self.defer_uavs {
            self.pending.restores_since(start);
        }
    }

    /// What the list being recorded wrote or tested against so far, since this was last asked.
    pub(crate) fn touched(&mut self, mut written: impl FnMut(u32, bool)) {
        for (id, state) in &mut self.states {
            if std::mem::take(&mut state.drawn) {
                written(*id, true);
            }
            if std::mem::take(&mut state.tested) {
                written(*id, false);
            }
        }
    }

    /// A list ends, and the same segment's next one runs right behind it: textures stay where they are, and what waits waits in that one.
    pub(crate) fn carry(&mut self) {
        self.carried = true;
    }

    pub(crate) fn split(&self) -> Box<Split> {
        let mut textures = Vec::with_capacity(self.states.len());
        let mut now = Vec::with_capacity(self.states.values().map(|s| s.now.len()).sum());
        for state in self.states.values() {
            textures.push((state.tex.clone(), state.twins.clone()));
            now.extend_from_slice(&state.now);
        }
        Box::new(Split { elide: self.elide, dense: self.dense, in_place: self.in_place, textures, now, pending: self.pending.clone() })
    }

    /// A queue wait is an acquire, never a release. Only carry exclusive
    /// graphics layouts that have already been established. There cannot be
    /// an intervening user on another queue without a preceding graphics
    /// signal (which ends the chain). Never carry pending handovers or
    /// shared/read-only depth across this ExecuteCommandLists boundary.
    /// A texture with twins, or one the title's processor reads in place,
    /// may be carried only while all of it is at home: then its texels are
    /// in the texture itself and nothing is left to hand back.
    pub(super) fn can_wait(&self) -> bool {
        self.pending.changes.is_empty() && self.behind.is_empty() && self.states.values().all(|s| {
            let held = s.twins.is_some() || s.tex.in_place.is_some();
            !(held && s.now.iter().any(|&l| l != Layout::Home)) && !s.now.contains(&Layout::DepthRead)
        })
    }

    pub(crate) fn carried(&self) -> bool {
        self.carried
    }

    pub(crate) fn emitted(&self) -> bool {
        self.emitted
    }

    #[cfg(test)]
    pub(super) fn defers_first_uses(&self) -> bool {
        self.pending.v2 && self.pending.optimize && self.defer_uavs
    }

    /// A list ends: everything goes home. Its [`Self::written`].
    pub(crate) fn leave(&mut self) -> Vec<Arc<Tex>> {
        self.carried = false;
        self.sleeping.clear();
        let written = self.written();
        self.bound.clear();
        self.settled = false;
        // Keep outstanding engine edges intact. Per-texture barriers already
        // cover the actual RT, UAV and depth layouts (including read-only depth).
        if self.scope_home {
            self.dirty.finish(&mut self.waits);
        } else {
            self.waits.all();
        }
        let compact = self.elide && self.pending.unwind(&mut self.states);
        for state in self.states.values_mut() {
            // As in LarpSandwich Native's Tracker::leave. After unwind a sleeping UAV
            // or a texture used earlier in the segment often has nothing to return.
            if self.pending.v2 && state.now.iter().all(|&l| l == Layout::Home) {
                continue;
            }
            if compact && state.twins.is_none() {
                self.pending.home(state);
            } else {
                let whole = Range::whole(&state.tex);
                Self::turn(&mut self.pending, &mut self.waits, &mut self.in_place_wrote, state, whole, |_, _| Layout::Home);
            }
        }
        written
    }

    /// Nothing recorded in the list is worth running: it is as if it had not begun (nothing was sent, everything is at home).
    pub(crate) fn forget(&mut self) {
        self.sleeping.clear();
        self.pending.clear();
        self.waits.clear();
    }

    /// The textures that left home in this segment.
    pub(crate) fn seen(&self) -> Vec<Arc<Tex>> {
        self.states.values().map(|s| s.tex.clone()).collect()
    }

    /// A segment of the engine's ended (no list is open): it says anew what it wants of a texture from here on.
    pub(crate) fn segment(&mut self) {
        debug_assert!(self.states.values().all(|s| s.now.iter().all(|l| *l == Layout::Home)));
        self.states.clear();
        self.in_place_wrote = false;
        self.sleeping.clear();
        self.behind.clear();
    }

    /// Whether a texture is written by shaders as far as the engine said (for the log).
    #[cfg(test)]
    fn layout(&self, tex: &Tex, subresource: usize) -> Layout {
        self.states.get(&tex.id).map_or(Layout::Home, |s| s.now[subresource])
    }

    /// No command has seen a layout between two changes that wait. So of a texture that was changed several times only the way from the first to the
    /// last counts, in as few parts as there can be, and no part has to wait for another: one call does for all. Where a depth texture's twins take
    /// over or give back, texels are copied on the way, and everything stays as it was said.
    fn settle(&mut self) {
        let Pending { changes, batch, before, again, optimize, .. } = &mut self.pending;
        if !self.dense || again.is_empty() || changes.iter().any(Change::hands_over) {
            return;
        }
        let mut returned = false;
        for id in again.drain(..) {
            let Some(state) = self.states.get_mut(&id) else {
                tracing::warn!(texture = id, "PC renderer: missing texture state while coalescing barriers");
                // The state owns the resource behind these borrowed pointers. Keep the wait and settle the other textures.
                changes.retain(|c| c.id != id);
                returned = true;
                continue;
            };
            self.last.clear();
            self.last.extend_from_slice(&state.now);
            let mut restored = true;
            for c in changes.iter().rev().filter(|c| c.id == id) {
                c.undo(state);
                restored &= c.restored && c.to == Layout::Written;
            }
            let [mips, slices, _] = shape(&state.tex);
            let (was, last) = (&state.now, &self.last);
            // As in Pending::push: what went to and fro has no barrier left, but what was written before must still be seen.
            returned |= changes.iter().filter(|c| c.id == id).any(|c| match c.range {
                Some(range) => range.each(mips, slices).any(|i| was[i] == last[i]),
                None => was.iter().zip(last).any(|(a, b)| a == b),
            });
            changes.retain(|c| c.id != id);
            parts([mips, slices], was, |i| last[i], *optimize, |from, to, range| changes.push(Change { restored, ..Change::new(state, from, to, range) }));
            state.now.copy_from_slice(&self.last);
        }
        *batch = 0;
        before.clear();
        if returned {
            self.waits.all();
        }
    }

    /// Puts the barriers that wait into the list, in front of a command of our own: what the engine said of what comes is not said of that.
    pub(crate) fn emit(&mut self, list: &ID3D12GraphicsCommandList7) {
        // This entry point precedes an opaque command, e.g. WriteBufferImmediate.
        // It may access buffers that never appear in a descriptor table.
        self.dirty.unknown = true;
        if !self.waits.none() {
            self.waits.all();
        }
        self.emit_said(list);
    }

    /// A clear or copy cannot use a UAV. After bind/visit, its own subresources are already
    /// accounted for. Leave unrelated UAV entries pending until an actual user: on a transfer-only
    /// list, leave() can then cancel the round trip. Never move waits, returns to COMMON, depth
    /// hand-offs or anything across an overlapping batch.
    pub(crate) fn emit_transfer(&mut self, list: &ID3D12GraphicsCommandList7) {
        self.transfers = self.transfers.wrapping_add(1);
        let v2 = self.pending.v2 && self.pending.optimize;
        if v2 && self.pending.changes.is_empty() {
            return self.emit_said(list);
        }
        self.settle();
        if !self.defer_uavs || !self.pending.before.is_empty() {
            return self.emit_said(list);
        }
        // First uses can arrive after open_list. Leave a whole batch of ordinary
        // COMMON -> UAV entries pending through an unrelated transfer. Never split
        // a batch that already has a wait, a target release or a twin handover.
        // The next emit_said consumes it even without a restore_uavs notification.
        if v2 && self.waits.none() && self.pending.changes.iter().all(|c| {
            c.from == Layout::Home && c.to == Layout::Written && c.twins[0] == 0 && !c.in_place
        }) {
            return;
        }
        if self.pending.changes.iter().any(Change::hands_over) {
            return self.emit_said(list);
        }
        let restore = |c: &Change| c.restored && c.to == Layout::Written;
        let resources = self.pending.resources;
        if self.pending.changes.iter().all(restore) {
            std::mem::swap(&mut self.pending.changes, &mut self.delayed);
            self.emit_said(list);
            std::mem::swap(&mut self.pending.changes, &mut self.delayed);
        } else {
            self.delayed.extend(self.pending.changes.extract_if(.., |c| restore(c)));
            self.emit_said(list);
            self.pending.changes.append(&mut self.delayed);
        }
        // emit_said may have cleared the filter while the delayed changes were out.
        if !self.pending.changes.is_empty() {
            self.pending.resources = resources;
        }
    }

    /// The same in front of a draw or dispatch of the engine's: what waits is what it said.
    pub(crate) fn emit_said(&mut self, list: &ID3D12GraphicsCommandList7) {
        if self.pending.changes.is_empty() && self.waits.none() {
            return;
        }
        self.emitted = true;
        self.settle();
        if self.pending.changes.is_empty() && super::recorder::opt2() {
            // A pure memory dependency needs no layout batches or texture scratch.
            self.counts.emitted += u64::from(put(list, &self.waits, &mut self.globals, &[], self.in_place));
            self.waits.clear();
            return;
        }
        let changes = &self.pending.changes;
        let starts = &mut self.pending.before;
        starts.push(self.pending.batch);
        let (before, after) = (&mut self.before, &mut self.after);
        for (n, &from) in starts.iter().enumerate() {
            let of = &changes[from..starts.get(n + 1).copied().unwrap_or(changes.len())];
            // What hands texels to twins or back has the copy between two barriers: both sides at home, then where they go.
            before.reserve(of.len());
            let mut hands = 0;
            for c in of {
                if !c.hands_over() {
                    if self.shares && c.from == Layout::Home
                        && let Some(state) = self.states.get_mut(&c.id)
                        && state.first != First::Wrote
                        && state.begins(c.to, self.elsewhere)
                    {
                        let (sync, access) = c.to.uses();
                        self.turns.push(alias::activation(c.resource, (c.to.api(c.near), sync, access)).1);
                        continue;
                    }
                    before.push(c.ordinary(self.scope_home));
                    continue;
                }
                hands += u64::from(c.copies());
                match (c.from, c.to) {
                    (Layout::Written, to) => {
                        before.extend(c.of_twins(Layout::Written, Layout::Home));
                        if to != Layout::Home {
                            after.push(barrier(c.resource, c.near, Layout::Home, to, c.range));
                        }
                    }
                    (from, _) => {
                        if from != Layout::Home {
                            before.push(barrier(c.resource, c.near, from, Layout::Home, c.range));
                        }
                        after.extend(c.of_twins(Layout::Home, Layout::Written));
                    }
                }
            }
            if hands == 0 {
                before.append(after);
            } else {
                self.waits.all();
            }
            self.counts.emitted += u64::from(put(list, &self.waits, &mut self.globals, before, self.in_place));
            before.clear();
            if !self.turns.is_empty() {
                alias::put(list, &alias::everything(), &self.turns);
                self.turns.clear();
                self.counts.emitted += 1;
            }
            self.waits.clear();
            if hands != 0 {
                of.iter().filter(|c| c.copies()).for_each(|c| hand_over(list, c));
                self.counts.handed += hands;
                self.waits.all();
                self.counts.emitted += u64::from(put(list, &self.waits, &mut self.globals, after, self.in_place));
                after.clear();
                self.waits.clear();
            }
        }
        self.counts.textures += changes.len() as u64;
        self.waits.clear();
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;
    use crate::render::textures::{DEPTH, Shape, TARGET, Textures, UNORDERED};
    use windows::core::Interface;

    type Call = (Vec<[i32; 4]>, Vec<([i32; 6], usize, [u32; 6])>);

    thread_local! {
        static PUT: std::cell::RefCell<Vec<Call>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    pub(super) fn put(waits: &Waits, textures: &[D3D12_TEXTURE_BARRIER]) {
        let waits = waits.api().map(|w| [w.SyncBefore.0, w.SyncAfter.0, w.AccessBefore.0, w.AccessAfter.0]).collect();
        let of = |b: &D3D12_TEXTURE_BARRIER| {
            let (s, r) = (&b.Subresources, b.pResource.as_ref().map_or(0, |r| windows::core::Interface::as_raw(r) as usize));
            let part = [s.IndexOrFirstMipLevel, s.NumMipLevels, s.FirstArraySlice, s.NumArraySlices, s.FirstPlane, s.NumPlanes];
            ([b.SyncBefore.0, b.SyncAfter.0, b.AccessBefore.0, b.AccessAfter.0, b.LayoutBefore.0, b.LayoutAfter.0], r, part)
        };
        PUT.with_borrow_mut(|all| all.push((waits, textures.iter().map(of).collect())));
    }

    fn texture(textures: &Textures, mips: u32, slices: u32, format: u32, flags: u32) -> Arc<Tex> {
        let tex = bare(textures, mips, slices, format, flags);
        textures.give_twins(&tex);
        tex
    }

    /// The same, and of a depth texture shaders write only the depth texture.
    fn bare(textures: &Textures, mips: u32, slices: u32, format: u32, flags: u32) -> Arc<Tex> {
        Arc::new(textures.make(Shape { dimension: 3, width: 64, height: 64, depth: slices, mips, format, samples: 1, flags }).expect("a texture"))
    }

    fn checked_gpu() -> Option<Gpu> {
        let debug = std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1");
        let Some(gpu) = Gpu::get() else {
            assert!(!debug, "debug verification requested but no D3D12 device");
            return None;
        };
        if debug {
            gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer must be active");
        }
        Some(gpu)
    }

    #[test]
    fn packed_runs_cover_exactly_the_changed_subresources() {
        use Layout::{Home, Written};
        let mut saved = 0;
        // All pairs of UAV masks on two four-mip slices. Equal layout pairs
        // must also break runs, even if other mips in the slice change.
        for bits in 0..=u16::MAX {
            let mask = |shift: usize| std::array::from_fn::<_, 8, _>(|i| if bits & (1 << (shift + i)) == 0 { Home } else { Written });
            let (was, want) = (mask(0), mask(8));
            let [plain, packed] = [false, true].map(|pack| {
                let mut now = was;
                let mut count = 0;
                parts([4, 2], &was, |i| want[i], pack, |from, to, range| {
                    count += 1;
                    assert_ne!(from, to);
                    let range = range.unwrap_or(Range { mips: [0, 4], slices: [0, 2], planes: [0, 1] });
                    for i in range.each(4, 2) {
                        assert_eq!((now[i], want[i]), (from, to));
                        now[i] = to;
                    }
                });
                assert_eq!(now, want);
                count
            });
            assert!(packed <= plain);
            saved += plain - packed;
        }
        assert!(saved > 0);
    }

    #[test]
    fn mixed_entries_pack_before_settle_even_with_filter_collisions() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let tex = texture(&textures, 6, 4, 28, UNORDERED);
        let work = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        let costs = [false, true].map(|optimize| {
            let mut t = Tracker { elide: true, dense: true, scope_home: true, defer_uavs: true, ..Default::default() };
            t.pending.optimize = optimize;
            let whole = Range::whole(&tex);
            t.state(&tex, Range { mips: [0, 3], ..whole }, true, false);
            t.state(&tex, Range { mips: [4, 2], slices: [1, 2], ..whole }, true, false);
            t.open_list(true);
            t.pending.resources = u64::MAX; // All probes must take the exact check.
            t.restore_uavs();
            let built = t.pending.changes.len();
            let mut card = Map::default();
            card.insert(tex.id, vec![Layout::Home; 24]);
            gpu.run(|list| {
                t.settle();
                follow(&t, &mut card);
                assert_eq!(card[&tex.id], &*t.states[&tex.id].want);
                t.emit_said(list);
                // SAFETY: a live buffer between the two barrier groups.
                unsafe { list.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: work.GetGPUVirtualAddress(), Value: 1 }, None) };
                t.memory();
                t.leave();
                follow(&t, &mut card);
                assert_eq!(card[&tex.id], [Layout::Home; 24]);
                t.emit_said(list);
            });
            assert_eq!(gpu.complaints(), Vec::<String>::new());
            (built, t.counts.textures, t.counts.emitted)
        });
        assert_eq!(costs, [(16, 8, 2), (2, 4, 2)]);
    }

    #[test]
    fn transfers_delay_only_unused_uav_enters_and_preserve_waits() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let [a, b, c] = [(); 3].map(|_| texture(&textures, 1, 1, 28, UNORDERED));
        let whole = Range::whole(&a);
        let bytes = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 64 * 256, D3D12_RESOURCE_FLAG_NONE);
        let format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
        let costs = [false, true].map(|optimize| {
            let pixels: Vec<_> = (0..64 * 256).map(|i| (i * 13) as u8 ^ u8::from(optimize)).collect();
            gpu.write_buffer(&bytes, 0, &pixels);
            gpu.copy_rows(&a.resource, &bytes, format, [64; 2], 256, true);
            let mut t = Tracker { elide: true, dense: true, scope_home: true, defer_uavs: true, ..Default::default() };
            t.pending.optimize = optimize;
            t.state(&a, whole, true, false);
            gpu.run(|list| {
                t.open_list(true);
                // The first draw wakes a but is skipped before recording a command.
                t.restore_uavs();
                t.emit_transfer(list);
                // SAFETY: identical textures at home. No shader uses a before leave.
                unsafe { list.CopyResource(&c.resource, &b.resource) };
                t.wait(Wait::COPIED);
                t.leave();
                assert!(!t.waits.none());
                t.emit_said(list);
            });
            let cost = (t.counts.emitted, t.counts.textures);
            gpu.run(|list| {
                t.open_list(true);
                t.restore_uavs();
                t.state(&c, whole, true, true);
                t.emit_said(list);
                assert_eq!(t.counts.textures - cost.1, 2);
                // A repeated UAV use still needs the requested global memory dependency.
                t.wait(Wait::FULL);
                t.state(&a, whole, true, true);
                assert!(t.pending.changes.is_empty() && !t.waits.none());
                t.emit_said(list);
                t.visit(&a, whole);
                t.emit_transfer(list);
                // SAFETY: the release to COMMON cannot be deferred.
                unsafe { list.CopyResource(&b.resource, &a.resource) };
                t.after_visit(&a, whole);
                t.wait(Wait::COPIED);
                // Only a may stay pending while c must return to COMMON. This
                // exercises the filter across extraction, emission and re-insertion.
                t.state(&c, whole, false, true);
                t.emit_transfer(list);
                assert!(t.waits.none());
                assert_eq!(t.pending.changes.len(), usize::from(optimize));
                // SAFETY: b and c have identical shapes, both at home.
                unsafe { list.CopyResource(&c.resource, &b.resource) };
                t.wait(Wait::COPIED);
                t.visit(&a, whole);
                if optimize {
                    assert!(t.pending.changes.is_empty() && !t.waits.none());
                }
                t.emit_transfer(list);
                // SAFETY: revisiting a cancelled its pending restore or released it.
                unsafe { list.CopyResource(&a.resource, &c.resource) };
                t.wait(Wait::COPIED);
                t.after_visit(&a, whole);
                t.emit_said(list);
                assert_eq!(t.layout(&a, 0), Layout::Written);
                t.leave();
                t.emit_said(list);
            });
            gpu.copy_rows(&a.resource, &bytes, format, [64; 2], 256, false);
            assert_eq!(gpu.read_buffer(&bytes, 0, 64 * 256), pixels);
            assert_eq!(gpu.complaints(), Vec::<String>::new());
            cost
        });
        assert_eq!(costs, [(2, 2), (1, 0)]);
    }

    fn uav_clear(gpu: &Gpu, uav: &Tex) -> impl Fn(&ID3D12GraphicsCommandList7, u32) {
        // SAFETY: matching R32_UINT views of the same texture, held through execution.
        let [visible, cpu] = [D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, D3D12_DESCRIPTOR_HEAP_FLAG_NONE].map(|flags| unsafe {
            let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, Flags: flags, NodeMask: 0 };
            let heap: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&desc).unwrap();
            gpu.device.CreateUnorderedAccessView(&uav.resource, None, None, heap.GetCPUDescriptorHandleForHeapStart());
            heap
        });
        // SAFETY: callers put the texture in UAV layout and retain both heaps through execution.
        move |l, value| unsafe {
            l.SetDescriptorHeaps(&[Some(visible.clone())]);
            l.ClearUnorderedAccessViewUint(visible.GetGPUDescriptorHandleForHeapStart(), cpu.GetCPUDescriptorHandleForHeapStart(), &uav.resource, &[value; 4], &[]);
        }
    }

    #[test]
    fn first_uses_wait_through_copies_until_a_real_uav_user() {
        use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R32_UINT;
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let [src, dst, uav] = [(); 3].map(|_| texture(&textures, 1, 1, 42, UNORDERED));
        let bytes = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 64 * 256, D3D12_RESOURCE_FLAG_NONE);
        let rows = |tex: &Tex, into| gpu.copy_rows(&tex.resource, &bytes, DXGI_FORMAT_R32_UINT, [64; 2], 256, into);
        let clear = uav_clear(&gpu, &uav);
        for consume in [false, true] {
            let costs = [false, true].map(|v2| {
                let mut t = Tracker { elide: true, dense: true, scope_home: true, defer_uavs: true, ..Default::default() };
                t.pending.optimize = true;
                t.pending.v2 = v2;
                let pixels: Vec<_> = (0..64 * 256).map(|i| (i * 13) as u8 ^ u8::from(v2)).collect();
                gpu.write_buffer(&bytes, 0, &pixels);
                rows(&src, true);
                rows(&uav, true);
                let value = 0xabcd1234u32 + u32::from(v2);
                gpu.run(|l| {
                    t.open_list(true);
                    t.state(&uav, Range::whole(&uav), true, true);
                    t.emit_transfer(l);
                    assert_eq!(t.pending.changes.len(), usize::from(v2));
                    // SAFETY: identical textures in COMMON, independent of the pending UAV.
                    unsafe { l.CopyResource(&dst.resource, &src.resource) };
                    t.wait(Wait::COPIED);
                    if consume {
                        t.restore_uavs();
                        t.emit_said(l);
                        assert_eq!(t.layout(&uav, 0), Layout::Written);
                        assert!(t.pending.changes.is_empty() && t.waits.none());
                        clear(l, value);
                        t.memory();
                    }
                    let mut touched = Vec::new();
                    t.touched(|id, wrote| touched.push((id, wrote)));
                    assert_eq!(touched, [(uav.id, true)]);
                    t.leave();
                    assert!(!t.waits.none());
                    t.emit_said(l);
                    assert_eq!(t.layout(&uav, 0), Layout::Home);
                });
                rows(&dst, false);
                assert_eq!(gpu.read_buffer(&bytes, 0, 64 * 256), pixels);
                rows(&uav, false);
                assert_eq!(gpu.read_buffer(&bytes, 0, 64 * 256), if consume { value.to_le_bytes().repeat(64 * 64) } else { pixels });
                assert_eq!(gpu.complaints(), Vec::<String>::new());
                (t.counts.emitted, t.counts.textures)
            });
            assert_eq!(costs, if consume { [(3, 2), (2, 2)] } else { [(2, 2), (1, 0)] });
        }
    }

    #[test]
    fn first_uses_keep_existing_batches_and_survive_a_discarded_continuation() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let [a, b] = [(); 2].map(|_| texture(&textures, 2, 1, 28, TARGET | UNORDERED));
        let whole = Range::whole(&a);
        let mut t = Tracker { elide: true, dense: true, scope_home: true, defer_uavs: true, ..Default::default() };
        t.pending.optimize = true;
        t.pending.v2 = true;
        gpu.run(|l| {
            t.open_list(true);
            t.state(&a, whole, true, true);
            t.wait(Wait::COPIED);
            t.emit_transfer(l);
            assert_eq!((t.counts.emitted, t.counts.textures), (1, 1));
            t.visit(&a, whole);
            t.state(&b, whole, true, true);
            t.emit_transfer(l);
            assert_eq!((t.counts.emitted, t.counts.textures), (2, 3));
            t.visit(&b, whole);
            t.emit_transfer(l);
            // SAFETY: both textures were released to COMMON before this copy.
            unsafe { l.CopyResource(&b.resource, &a.resource) };
            t.wait(Wait::COPIED);
            t.leave();
            t.emit_said(l);
            t.segment();
            t.open_list(true);
            t.state(&b, Range::one(0, 2, 1), true, true);
            t.emit_said(l);
            t.state(&b, Range::one(1, 2, 1), true, true);
            t.emit_transfer(l);
            assert_eq!(t.pending.changes.len(), 1);
            t.carry();
            t.split().finish(l);
            // SAFETY: finish returned mip 0 and discarded the unissued entry of mip 1.
            unsafe { l.CopyResource(&a.resource, &b.resource) };
        });
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn lighting_first_uses_preserve_barriers_and_touches() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let single = texture(&textures, 1, 1, 28, TARGET | UNORDERED);
        let copy = texture(&textures, 1, 1, 28, TARGET | UNORDERED);
        let bytes = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 64 * 256, D3D12_RESOURCE_FLAG_NONE);
        let format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
        let chain = texture(&textures, 4, 2, 28, UNORDERED);
        let mut trackers = [false, true].map(|lighting| Tracker { lighting, ..Tracker::recording(false) });
        let [whole, levels] = [&single, &chain].map(|tex| Range::whole(tex));
        let mip = Range::one(6, 4, 2);
        let target = Bound { tex: single.clone(), range: whole, layout: Layout::Target };
        let mut traces = Vec::new();
        for t in &mut trackers {
            let pixels: Vec<_> = (0..64 * 256).map(|i| (i * 13) as u8 ^ u8::from(t.lighting)).collect();
            gpu.write_buffer(&bytes, 0, &pixels);
            gpu.copy_rows(&single.resource, &bytes, format, [64; 2], 256, true);
            let mut trace = Vec::new();
            gpu.run(|list| {
                t.enter(true);
                t.state(&single, whole, false, true);
                t.state(&single, whole, true, false);
                t.bind(std::slice::from_ref(&target));
                t.state(&single, whole, true, true);
                assert!(!t.targets_settled());
                t.unbind();
                trace.push(t.pending.changes.clone());
                t.emit_said(list);
                t.touched(|_, _| {});
                t.state(&single, whole, true, true);
                let mut touched = Vec::new();
                t.touched(|id, drawn| touched.push((id, drawn)));
                assert_eq!(touched, [(single.id, true)]);
                t.state(&chain, mip, true, true);
                trace.push(t.pending.changes.clone());
                t.emit_said(list);
                t.state(&chain, levels, true, true);
                t.state(&single, whole, false, true);
                t.state(&single, whole, true, true);
                assert!(!t.waits.none());
                t.settle();
                trace.push(t.pending.changes.clone());
                t.emit_said(list);
                t.leave();
                t.emit_said(list);
                // SAFETY: identical textures, both back in COMMON for the copy.
                unsafe { list.CopyResource(&copy.resource, &single.resource) };
            });
            gpu.copy_rows(&copy.resource, &bytes, format, [64; 2], 256, false);
            assert_eq!(gpu.read_buffer(&bytes, 0, 64 * 256), pixels);
            traces.push(trace);
        }
        assert_eq!(traces[0], traces[1]);
        let counts = trackers.map(|t| (t.counts.emitted, t.counts.textures, t.counts.handed));
        assert_eq!(counts[0], counts[1]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    #[ignore = "GPU timestamps and CPU recording cost, run optimized with --nocapture"]
    fn barrier_v2_transfer_cost() {
        // As in LarpSandwich Native's barriers_cost.rs, bracket repeated work with
        // GPU timestamps. Record both paths in alternating order on the same device.
        const N: u64 = 256;
        let gpu = checked_gpu().expect("D3D12 device");
        let textures = Textures::new(&gpu.device).unwrap();
        let [src, dst, uav] = [(); 3].map(|_| texture(&textures, 1, 1, 42, UNORDERED));
        let clear = uav_clear(&gpu, &uav);
        let times = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
        let mut queries: Option<ID3D12QueryHeap> = None;
        // SAFETY: two timestamps resolved into a 16-byte buffer on the direct queue.
        let rate = unsafe {
            gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
            gpu.queue.GetTimestampFrequency().unwrap() as f64
        };
        let queries = queries.unwrap();
        for consume in [false, true] {
            let mut samples = [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
            for round in 0..22 {
                for mode in [round % 2, 1 - round % 2] {
                    let mut t = Tracker::recording(false);
                    t.pending.v2 = mode == 1;
                    let mut cpu = 0;
                    // SAFETY: matching textures, UAV and queries live through gpu.run.
                    gpu.run(|l| unsafe {
                        l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        let start = std::time::Instant::now();
                        for i in 0..N {
                            t.open_list(true);
                            t.state(&uav, Range::whole(&uav), true, true);
                            t.emit_transfer(l);
                            l.CopyResource(&dst.resource, &src.resource);
                            t.wait(Wait::COPIED);
                            if consume {
                                t.restore_uavs();
                                t.emit_said(l);
                                clear(l, i as u32);
                                t.memory();
                            }
                            t.leave();
                            t.emit_said(l);
                            t.segment();
                        }
                        cpu = start.elapsed().as_nanos();
                        l.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        l.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &times, 0);
                    });
                    let bytes = gpu.read_buffer(&times, 0, 16);
                    let tick = |i| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
                    if round >= 2 {
                        samples[mode].0.push(cpu as f64 / N as f64);
                        samples[mode].1.push((tick(8) - tick(0)) as f64 * 1e9 / rate / N as f64);
                    }
                    assert_eq!(gpu.complaints(), Vec::<String>::new());
                }
            }
            for (mode, (mut cpu, mut card)) in samples.into_iter().enumerate() {
                cpu.sort_by(f64::total_cmp);
                card.sort_by(f64::total_cmp);
                eprintln!("UAV user={consume} v2={mode} median {:.1} ns CPU recording, {:.1} ns GPU per iteration", cpu[cpu.len() / 2], card[card.len() / 2]);
            }
        }
    }

    #[test]
    #[ignore = "CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
    fn barrier_list_cost() {
        use std::hint::black_box;
        use std::time::Instant;
        let gpu = checked_gpu().expect("D3D12 device");
        let textures = Textures::new(&gpu.device).unwrap();
        for (name, count, active, mips, slices) in [("single", 5, 5, 1, 1), ("wide", 32, 32, 1, 1), ("mixed", 8, 8, 6, 4), ("sparse", 32, 2, 1, 1)] {
            let views: Vec<_> = (0..count).map(|_| texture(&textures, mips, slices, 28, UNORDERED)).collect();
            let mut trackers = [(false, false), (true, false), (true, true)].map(|(optimize, v2)| {
                let mut t = Tracker { elide: true, dense: true, scope_home: true, defer_uavs: true, ..Default::default() };
                t.pending.optimize = optimize;
                t.pending.v2 = v2;
                for (i, tex) in views.iter().enumerate() {
                    let whole = Range::whole(tex);
                    if mips == 1 {
                        t.state(tex, whole, true, false);
                        if i >= active {
                            t.state(tex, whole, false, false);
                        }
                    } else {
                        t.state(tex, Range { mips: [0, 3], ..whole }, true, false);
                        t.state(tex, Range { mips: [4, 2], slices: [1, 2], ..whole }, true, false);
                    }
                }
                t
            });
            // Simulate submission by consuming the settled batch. Device creation,
            // API calls, allocation warmup and the first three rounds are untimed.
            let record = |t: &mut Tracker| {
                t.open_list(true);
                t.restore_uavs();
                let built = t.pending.changes.len();
                t.settle();
                let entered = black_box(&t.pending.changes).len();
                t.pending.clear();
                t.touched(|id, written| { black_box((id, written)); });
                t.leave();
                let returned = black_box(&t.pending.changes).len();
                t.pending.clear();
                (built, entered + returned)
            };
            let costs = trackers.each_mut().map(record);
            if mips > 1 {
                assert_eq!(costs, [(128, 64), (16, 32), (16, 32)]);
            } else {
                assert_eq!(costs, [(active, 2 * active); 3]);
            }
            let mut samples = [Vec::new(), Vec::new(), Vec::new()];
            for round in 0..24 {
                for mode in [round % 3, (round + 1) % 3, (round + 2) % 3] {
                    let start = Instant::now();
                    for _ in 0..2048 {
                        black_box(record(&mut trackers[mode]));
                    }
                    if round >= 3 {
                        samples[mode].push(start.elapsed().as_nanos() as f64 / 2048.);
                    }
                }
            }
            for (mode, mut times) in samples.into_iter().enumerate() {
                times.sort_by(f64::total_cmp);
                eprintln!("{name} barrier_opt={} v2={} median {:.1} ns/list, {} built on entry, {} transitions/list",
                    u8::from(mode != 0), u8::from(mode == 2), times[times.len() / 2], costs[mode].0, costs[mode].1);
            }
        }
    }

    #[test]
    #[ignore = "CPU microbenchmark, run with optimized tequila-pc and --nocapture"]
    fn lighting_layout_cost() {
        use std::hint::black_box;
        use std::time::Instant;
        let gpu = checked_gpu().expect("D3D12 device");
        let textures = Textures::new(&gpu.device).unwrap();
        let views: Vec<_> = (0..40).map(|_| texture(&textures, 1, 1, 28, UNORDERED)).collect();
        let mut t = Tracker::recording(false);
        let mut samples = [Vec::new(), Vec::new()];
        // Reads and writes between commands in the lighting setup capture, including
        // the copy before the first dispatch. Only the CPU tracking is timed.
        let batches = [(327, 1), (3, 4), (0, 1), (0, 1), (4, 15), (0, 0), (0, 2), (0, 0), (0, 3), (0, 0), (0, 0), (0, 6), (6, 7)];
        for round in 0..18 {
            for mode in [round % 2, 1 - round % 2] {
                t.lighting = mode != 0;
                let start = Instant::now();
                for _ in 0..1024 {
                    let mut next = 0;
                    for (reads, writes) in batches {
                        for tex in views.iter().cycle().take(reads) {
                            t.state(black_box(tex), Range::whole(tex), false, true);
                        }
                        for tex in &views[next..next + writes] {
                            t.state(black_box(tex), Range::whole(tex), true, true);
                        }
                        next += writes;
                        black_box(&t.pending);
                        t.pending.clear();
                    }
                    t.states.clear();
                }
                samples[mode].push(start.elapsed().as_nanos() as f64 / 1024.);
            }
        }
        for (mode, mut times) in samples.into_iter().enumerate() {
            times.sort_by(f64::total_cmp);
            eprintln!("lighting={mode} 380 first uses median {:.2} ns", times[times.len() / 2]);
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn layouts_are_the_same_kept_inline_or_on_the_heap() {
        for count in [1, 2, FEW, FEW + 1, 60] {
            let (mut inline, mut heap) = (Layouts::home(count, true), Layouts::home(count, false));
            assert_eq!(matches!(inline, Layouts::Few { .. }), count <= FEW);
            assert!(matches!(heap, Layouts::Many(_)));
            assert_eq!(*inline, vec![Layout::Home; count][..]);
            for all in [&mut inline, &mut heap] {
                all[count - 1] = Layout::Written;
            }
            assert_eq!(*inline, *heap);
            assert_eq!(inline.iter().filter(|l| **l == Layout::Written).count(), 1);
            for all in [&mut inline, &mut heap] {
                all.fill(Layout::Target);
            }
            assert_eq!(*inline, *heap);
        }
    }

    #[test]
    fn what_is_read_in_place_is_told_once_for_each_time_it_was_written() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        // (Its object is told a place in memory that can be read; nothing is brought there.)
        let memory = vec![0u64; 4096];
        let shape = [3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, 28, 1, 0, 0x100, TARGET, 0];
        let object = crate::render::resources::tests::plain(shape, memory.as_ptr() as u64);
        let read = textures.of(object, &shape).expect("a texture");
        assert!(read.in_place.is_some());
        let other = texture(&textures, 1, 1, 28, TARGET | UNORDERED);
        let ids = |all: Vec<Arc<Tex>>| all.iter().map(|t| t.id).collect::<Vec<_>>();
        let target = |tex: &Arc<Tex>| [Bound { tex: tex.clone(), range: Range::whole(tex), layout: Layout::Target }];
        let mut t = Tracker::default();
        t.enter(true);
        // Of what is not read in place nothing is told.
        t.state(&other, Range::whole(&other), true, true);
        assert!(!t.in_place_wrote && t.written().is_empty());
        // Drawn into; and the way back home is no write.
        t.bind(&target(&read));
        assert_eq!(ids(t.written()), [read.id]);
        assert!(t.written().is_empty());
        t.unbind();
        assert!(!t.in_place_wrote && t.written().is_empty());
        // Copied into, and over a split the first list's writes are still told at the end.
        t.wrote(&read);
        t.carry();
        t.enter(true);
        assert_eq!(ids(t.leave()), [read.id]);
        assert!(t.leave().is_empty());
        // A segment forgets what was not asked for.
        t.wrote(&read);
        t.segment();
        assert!(!t.in_place_wrote && t.written().is_empty());
    }

    #[test]
    fn missing_state_does_not_interrupt_live_uav_restores_unwind_or_coalescing() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let live = texture(&textures, 2, 1, 28, UNORDERED);
        let stale = texture(&textures, 2, 1, 28, UNORDERED);
        let mut t = Tracker { elide: true, dense: true, scope_home: true, defer_uavs: true, ..Default::default() };
        t.state(&live, Range::whole(&live), true, false);
        t.open_list(true);
        t.sleeping.insert(0, stale.id);
        t.restore_uavs();
        assert!(t.sleeping.is_empty());
        assert_eq!((t.counts.entered, t.layout(&live, 0)), (1, Layout::Written));

        // The missing entry is first in reverse order. The live change still has to be undone.
        t.state(&stale, Range::whole(&stale), true, true);
        t.states.remove(&stale.id);
        assert!(t.pending.unwind(&mut t.states));
        assert!(t.pending.changes.is_empty());
        assert_eq!((t.layout(&live, 0), t.layout(&live, 1)), (Layout::Home, Layout::Home));

        for tex in [&stale, &live] {
            for mip in 0..2 {
                t.state(tex, Range::one(mip, 2, 1), true, true);
            }
        }
        t.states.remove(&stale.id);
        t.settle();
        assert_eq!(t.pending.changes, [Change::new(&State::new(&live, InPlace::default()), Layout::Home, Layout::Written, None)]);
        assert!(t.pending.again.is_empty() && !t.waits.none());
        gpu.run(|l| {
            t.emit_said(l);
            t.leave();
            t.emit_said(l);
            // SAFETY: the textures match and the live mips have returned to COMMON. The stale texture never left it.
            unsafe { l.CopyResource(&stale.resource, &live.resource) };
        });
        assert_eq!(t.counts.textures, 2);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn ordinary_uavs_sleep_through_transfers_and_only_live_mips_enter_after_a_split() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let tex = texture(&textures, 2, 1, 28, UNORDERED);
        let other = texture(&textures, 2, 1, 28, UNORDERED);
        let mut t = Tracker { elide: true, scope_home: true, defer_uavs: true, ..Default::default() };
        t.state(&tex, Range::whole(&tex), true, false);
        gpu.run(|l| {
            t.open_list(true);
            t.emit_transfer(l);
            // SAFETY: both textures have identical shapes and are in COMMON.
            unsafe { l.CopyResource(&other.resource, &tex.resource) };
            t.wait(Wait::COPIED);
            t.leave();
            t.emit_said(l);
            assert_eq!((t.counts.entered, t.counts.textures), (0, 0));
            t.open_list(true);
            t.carry();
            t.open_list(true);
            t.state(&tex, Range::one(0, 2, 1), false, true);
            t.restore_uavs();
            assert_eq!((t.layout(&tex, 0), t.layout(&tex, 1)), (Layout::Home, Layout::Written));
            t.emit_said(l);
            t.leave();
            t.emit_said(l);
            assert_eq!((t.counts.entered, t.counts.textures), (1, 2));
        });
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn scoped_globals_and_execution_edges_close_and_execute_without_warnings() {
        let Some(gpu) = checked_gpu() else { return };
        let mut t = Tracker { scope_home: true, ..Default::default() };
        let no = D3D12_BARRIER_ACCESS_NO_ACCESS.0 as u32;
        let buffer = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        gpu.run(|list| {
            // SAFETY: a live, aligned buffer with room for all 32 independent writes.
            let va = unsafe { buffer.GetGPUVirtualAddress() };
            for mask in 0..32 {
                t.enter(true);
                let compute = D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32;
                t.wait(Wait::of([compute; 2], [no; 2]).unwrap());
                t.emit_said(list);
                let graphics = mask & 1 != 0;
                t.dirty.shaders(graphics, graphics, graphics, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0);
                if mask & 16 != 0 {
                    // SAFETY: one distinct DWORD per iteration, within the buffer.
                    unsafe { list.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: va + 4 * u64::from(mask), Value: mask }, None) };
                    t.dirty.copied();
                }
                t.leave();
                assert_ne!(t.waits.api().next().unwrap().SyncBefore, D3D12_BARRIER_SYNC_ALL);
                t.emit_said(list);
            }
        });
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn home_returns_only_emitted_ranges_and_keeps_read_only_depth_and_the_global_wait() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let colour = texture(&textures, 5, 3, 28, TARGET | UNORDERED);
        let depth = texture(&textures, 1, 1, 45, DEPTH);
        let work = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        let used = Range { mips: [1, 2], slices: [0, 2], planes: [0, 1] };
        let all = Range::whole(&colour);
        for elide in [false, true] {
            let mut t = Tracker { elide, ..Default::default() };
            gpu.run(|l| {
                t.enter(true);
                t.state(&colour, used, true, true);
                t.bind(&[Bound { tex: depth.clone(), range: Range::whole(&depth), layout: Layout::DepthRead }]);
                t.emit(l);
                // SAFETY: a real command on a live buffer between the two barrier groups.
                unsafe { l.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: work.GetGPUVirtualAddress(), Value: 1 }, None) };
                // Eleven more subresources leave Home on paper. The overlapping whole-resource
                // return starts a second batch. Neither has reached the command list.
                t.state(&colour, all, true, true);
                t.visit(&colour, all);
                assert!(!t.pending.before.is_empty());
                let before = (t.counts.emitted, t.counts.textures);
                t.leave();
                assert!(!t.waits.none());
                let read = t.pending.changes.iter().find(|c| c.id == depth.id).unwrap();
                assert_eq!((read.from, read.to), (Layout::DepthRead, Layout::Home));
                if elide {
                    assert!(t.pending.before.is_empty());
                    let returned = t.pending.changes.iter().find(|c| c.id == colour.id).unwrap();
                    assert_eq!((returned.from, returned.to, returned.range), (Layout::Written, Layout::Home, Some(used)));
                }
                t.emit(l);
                let cost = (t.counts.emitted - before.0, t.counts.textures - before.1);
                assert_eq!(cost, if elide { (1, 2) } else { (2, 13) });
                assert!(t.before.is_empty() && t.after.is_empty() && t.pending.changes.is_empty());
                assert!(t.before.capacity() >= 2 && t.pending.changes.capacity() >= 11);
                assert!((0..15).all(|i| t.layout(&colour, i) == Layout::Home));
                assert_eq!(t.layout(&depth, 0), Layout::Home);
            });
            assert_eq!(gpu.complaints(), Vec::<String>::new());
        }
    }

    #[test]
    fn compute_returns_real_writes_and_cancels_only_pending_mips_even_on_an_abandoned_split() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let tex = texture(&textures, 4, 2, 28, UNORDERED);
        let other = texture(&textures, 4, 2, 28, UNORDERED);
        let part = Range { mips: [1, 2], slices: [0, 2], planes: [0, 1] };
        for abandoned in [false, true] {
            let mut t = Tracker { elide: true, ..Default::default() };
            // SAFETY: the textures match, both copies use COMMON, and the allocator and resources
            // live until execution is complete on the compute queue.
            unsafe {
                let kind = D3D12_COMMAND_LIST_TYPE_COMPUTE;
                let allocator: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(kind).unwrap();
                let list: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, kind, &allocator, None).unwrap();
                t.enter(false);
                t.emit(&list);
                list.CopyResource(&tex.resource, &other.resource);
                t.wait(Wait::COPIED);
                t.state(&tex, part, true, true);
                t.emit_said(&list);
                t.state(&tex, Range::whole(&tex), true, true);
                if abandoned {
                    t.split().finish(&list);
                } else {
                    t.leave();
                    assert_eq!(t.pending.changes.len(), 1);
                    assert_eq!(t.pending.changes[0].range, Some(part));
                    t.emit(&list);
                }
                list.CopyResource(&other.resource, &tex.resource);
                list.Close().unwrap();
                gpu.execute_beside(&list);
            }
            assert_eq!(gpu.complaints(), Vec::<String>::new());
        }
    }

    #[test]
    fn home_is_used_again_in_the_same_execute_and_unused_restores_cancel() {
        let Some(gpu) = checked_gpu() else { return };
        let compute = Tracker::recording(true);
        assert!(!compute.scope_home && !compute.defer_uavs);
        let direct = Tracker::recording(false);
        assert_eq!(direct.pending.v2, super::super::dlss_inputs::says("LARP_PC_BARRIER_V2"));
        assert_eq!(direct.elide, super::super::dlss_inputs::says("LARP_PC_LAYOUT_ELIDE"));
        assert_eq!(direct.defer_uavs, direct.elide && super::super::dlss_inputs::says("LARP_PC_RENDER_DEFER_UAVS"));
        let textures = Textures::new(&gpu.device).unwrap();
        let [src, dst, uav] = [(); 3].map(|_| texture(&textures, 1, 1, 28, UNORDERED));
        let bytes = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 64 * 256, D3D12_RESOURCE_FLAG_NONE);
        let pixels: Vec<_> = (0..64 * 256).map(|i| (i * 13) as u8).collect();
        let format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
        gpu.write_buffer(&bytes, 0, &pixels);
        gpu.copy_rows(&src.resource, &bytes, format, [64; 2], 256, true);
        let mut t = Tracker { elide: true, scope_home: true, defer_uavs: true, ..Default::default() };
        let whole = Range::whole(&uav);
        // SAFETY: all three lists and their shared allocator live until the queue is through.
        // The copies use matching textures in COMMON. The last one reads back the first copy.
        unsafe {
            let kind = D3D12_COMMAND_LIST_TYPE_DIRECT;
            let a: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(kind).unwrap();
            let mut lists = Vec::new();
            for i in 0..3 {
                let l: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, kind, &a, None).unwrap();
                t.enter(true);
                match i {
                    0 => {
                        l.CopyResource(&uav.resource, &src.resource);
                        t.wait(Wait::COPIED);
                        t.state(&uav, whole, true, true);
                        t.emit_said(&l);
                    }
                    1 => {
                        // An unrelated transfer still gets its wait. No round trip for the UAV.
                        t.wait(Wait::COPIED);
                        t.emit_transfer(&l);
                        assert!(t.waits.none() && t.emitted());
                        assert_eq!(t.pending.changes.len(), 1);
                        l.CopyResource(&dst.resource, &src.resource);
                    }
                    _ => {
                        // A shader command would consume the restore. Then the copy needs Home.
                        t.emit_transfer(&l);
                        assert!(!t.emitted());
                        t.emit_said(&l);
                        assert_eq!(t.counts.textures, 3);
                        t.visit(&uav, whole);
                        t.emit_transfer(&l);
                        l.CopyResource(&dst.resource, &uav.resource);
                        t.after_visit(&uav, whole);
                    }
                }
                if i != 0 {
                    t.wait(Wait::COPIED);
                }
                t.leave();
                // Exercise the recorder's exact release, without widening it
                // to all stages via the opaque-command path.
                assert_eq!(t.waits.api().next().unwrap().SyncBefore, D3D12_BARRIER_SYNC_COPY);
                t.emit_said(&l);
                assert_eq!(t.counts.textures, [2, 2, 4][i]);
                assert_eq!(t.layout(&uav, 0), Layout::Home);
                l.Close().unwrap();
                lists.push(Some(l.cast::<ID3D12CommandList>().unwrap()));
            }
            gpu.queue.ExecuteCommandLists(&lists);
            let fence: ID3D12Fence = gpu.device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
            gpu.queue.Signal(&fence, 1).unwrap();
            fence.SetEventOnCompletion(1, Default::default()).unwrap();
        }
        gpu.copy_rows(&dst.resource, &bytes, format, [64; 2], 256, false);
        assert_eq!(gpu.read_buffer(&bytes, 0, 64 * 256), pixels);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn the_engines_short_ranges_and_barriers_name_the_same_parts() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).expect("textures");
        let t = texture(&textures, 5, 3, 28, TARGET);
        let r = |mips, slices, planes| Range { mips, slices, planes };
        assert_eq!(Range::of_engine([0xffff, 0xffff, 0xffff], &t), r([0, 5], [0, 3], [0, 1]));
        // Level 2 to 3 of slice 1.
        assert_eq!(Range::of_engine([2 | 1 << 5, 2 | 1 << 5, 0x5003], &t), r([2, 2], [1, 1], [0, 1]));
        assert_eq!(Range::of_barrier([2, 2, 1, 1, 0, 1], &t), r([2, 2], [1, 1], [0, 1]));
        assert_eq!(Range::of_barrier([u32::MAX, 0, 0, 0, 0, 0], &t), Range::whole(&t));
        assert_eq!(Range::of_barrier([7, 0, 0, 0, 0, 0], &t), r([2, 1], [1, 1], [0, 1]));
        // Past the end: what there is of it.
        assert_eq!(Range::of_barrier([4, 9, 2, 9, 0, 9], &t), r([4, 1], [2, 1], [0, 1]));
        assert_eq!(r([1, 2], [1, 2], [0, 1]).each(5, 3).collect::<Vec<_>>(), [6, 7, 11, 12]);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// What a card would make of the barriers that wait: each batch's are of different parts, and find the layouts they name.
    fn follow(t: &Tracker, card: &mut Map<u32, Vec<Layout>>) -> usize {
        let p = &t.pending;
        let starts: Vec<_> = p.before.iter().copied().chain([p.batch, p.changes.len()]).collect();
        for batch in starts.windows(2) {
            let mut seen = std::collections::HashSet::new();
            for c in &p.changes[batch[0]..batch[1]] {
                let layouts = card.get_mut(&c.id).expect("one of the test's");
                let which: Vec<_> = c.range.map_or_else(|| (0..layouts.len()).collect(), |r| r.each(c.of[0], c.of[1]).collect());
                for i in which {
                    assert!(seen.insert((c.id, i)), "a part twice in one call");
                    assert_eq!(layouts[i], c.from);
                    layouts[i] = c.to;
                }
            }
        }
        p.changes.len()
    }

    /// The same said to a tracker that settles what waits and to one that does not: the same layouts in front of every command, and the card takes
    /// the barriers of both.
    #[test]
    fn settled_barriers_lead_to_the_same_layouts_in_fewer_calls() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let colours = [(); 2].map(|()| texture(&textures, 4, 3, 28, TARGET | UNORDERED));
        let depth = texture(&textures, 1, 2, 118, DEPTH);
        let work = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        let all = [&colours[0], &colours[1], &depth];
        for defer_uavs in [false, true] {
            let costs = [(false, false, false), (true, false, false), (true, true, false), (true, true, true)].map(|(dense, optimize, v2)| {
                let mut t = Tracker { elide: true, scope_home: true, defer_uavs, dense, ..Default::default() };
                t.pending.optimize = optimize;
                t.pending.v2 = v2;
                let mut card: Map<u32, Vec<Layout>> = all.iter().map(|x| (x.id, vec![Layout::Home; shape(x).iter().product::<u32>() as usize])).collect();
                let (mut told, mut barriers) = (Vec::new(), 0);
                // (The same numbers for both.)
                let mut seed = 0x1234_5678_u32;
                let mut next = |n: u32| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed % n
                };
                for _ in 0..24 {
                    gpu.run(|l| {
                        t.enter(true);
                        for _ in 0..12 {
                            for _ in 0..1 + next(6) {
                                let tex = all[next(2) as usize];
                                let (m, s) = (next(4), next(3));
                                let part = if next(4) == 0 { Range::whole(tex) } else { Range { mips: [m, 1 + next(4 - m)], slices: [s, 1 + next(3 - s)], planes: [0, 1] } };
                                match next(6) {
                                    0 => t.state(tex, part, false, true),
                                    1 | 2 => t.state(tex, part, true, true),
                                    3 => {
                                        let colour = Bound { tex: tex.clone(), range: Range { mips: [m, 1], slices: [s, 1], planes: [0, 1] }, layout: Layout::Target };
                                        let plane = |p| Range { planes: [p, 1], ..Range::whole(&depth) };
                                        let stencil = if next(2) == 0 { Layout::Depth } else { Layout::DepthRead };
                                        t.bind(&[
                                            colour,
                                            Bound { tex: depth.clone(), range: plane(0), layout: Layout::DepthRead },
                                            Bound { tex: depth.clone(), range: plane(1), layout: stencil },
                                        ]);
                                    }
                                    4 => t.unbind(),
                                    _ => {
                                        t.visit(tex, part);
                                        t.after_visit(tex, part);
                                    }
                                }
                            }
                            if next(3) == 0 {
                                // A copy between two whole levels, as the transfers ask for it.
                                let part = Range { mips: [1, 1], slices: [2, 1], planes: [0, 1] };
                                t.visit(&colours[0], part);
                                t.visit(&colours[1], part);
                                t.emit_transfer(l);
                                assert!([0, 1].iter().all(|&i| t.layout(&colours[i], 9) == Layout::Home));
                                assert!(t.pending.changes.iter().all(|c| c.restored || v2 && c.from == Layout::Home && c.to == Layout::Written));
                                let place = |tex: &Tex| D3D12_TEXTURE_COPY_LOCATION {
                                    pResource: std::mem::ManuallyDrop::new(Some(tex.resource.clone())),
                                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 9 },
                                };
                                let (mut to, mut from) = (place(&colours[1]), place(&colours[0]));
                                // SAFETY: the same level of textures of one shape, both at home; the references are given back once.
                                unsafe {
                                    l.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                                    std::mem::ManuallyDrop::drop(&mut to.pResource);
                                    std::mem::ManuallyDrop::drop(&mut from.pResource);
                                }
                                t.wait(Wait::COPIED);
                                t.after_visit(&colours[0], part);
                                t.after_visit(&colours[1], part);
                                // (What the card has now: all but what still waits.)
                                for x in all {
                                    card.insert(x.id, (0..card[&x.id].len()).map(|i| t.layout(x, i)).collect());
                                }
                                for c in t.pending.changes.iter().rev() {
                                    let layouts = card.get_mut(&c.id).unwrap();
                                    match c.range {
                                        Some(r) => r.each(c.of[0], c.of[1]).for_each(|i| layouts[i] = c.from),
                                        None => layouts.fill(c.from),
                                    }
                                }
                                continue;
                            }
                            t.settle();
                            if dense {
                                assert!(t.pending.before.is_empty() && t.pending.again.is_empty());
                            }
                            barriers += follow(&t, &mut card);
                            t.emit_said(l);
                            for x in all {
                                assert!(card[&x.id].iter().enumerate().all(|(i, &on)| t.layout(x, i) == on));
                                told.extend_from_slice(&card[&x.id]);
                            }
                            // SAFETY: a live buffer of ours.
                            unsafe { l.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: work.GetGPUVirtualAddress(), Value: 1 }, None) };
                            t.memory();
                        }
                        t.leave();
                        barriers += follow(&t, &mut card);
                        t.emit_said(l);
                        assert!(card.values().flatten().all(|&on| on == Layout::Home));
                    });
                }
                assert_eq!(gpu.complaints(), Vec::<String>::new(), "settled: {dense}");
                (told, t.counts.emitted, barriers)
            });
            let [(plain, calls, barriers), (settled, fewer, less), (packed, _, _), (delayed, _, _)] = costs;
            assert_eq!(plain, settled);
            assert_eq!(plain, packed);
            assert_eq!(plain, delayed);
            assert!(fewer < calls && less < barriers, "{fewer} calls of {calls}, {less} barriers of {barriers}");
        }
    }

    /// The usual ways, one by one: what is left of them, and that a write in front of a way to and fro is still waited for.
    #[test]
    fn of_several_changes_the_way_from_the_first_to_the_last_is_left() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let colour = texture(&textures, 4, 2, 28, TARGET | UNORDERED);
        let depth = texture(&textures, 1, 1, 45, DEPTH);
        let whole = Range::whole(&colour);
        let level = |m, n| Range { mips: [m, n], ..whole };
        let left = |t: &Tracker| t.pending.changes.iter().map(|c| (c.from, c.to, c.range)).collect::<Vec<_>>();
        let work = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        let mut t = Tracker { elide: true, dense: true, ..Default::default() };
        gpu.run(|l| {
            // SAFETY: a live buffer of ours. (The debug layer wants a command between barriers.)
            let command = || unsafe { l.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: work.GetGPUVirtualAddress(), Value: 1 }, None) };
            t.enter(true);
            // Level by level: one barrier for all of it.
            (0..4).for_each(|m| t.state(&colour, level(m, 1), true, true));
            t.settle();
            assert_eq!(left(&t), [(Layout::Home, Layout::Written, None)]);
            assert!(t.waits.none());
            t.emit_said(l);
            command();
            // All of it goes to be read, and a level is written on: that one has no change left, but it is waited for.
            t.state(&colour, whole, false, true);
            t.state(&colour, level(1, 1), true, true);
            assert_eq!(t.pending.before.len(), 1);
            t.settle();
            assert_eq!(left(&t), [(Layout::Written, Layout::Home, Some(level(0, 1))), (Layout::Written, Layout::Home, Some(level(2, 2)))]);
            assert_eq!(t.waits.api().next().unwrap().SyncBefore, D3D12_BARRIER_SYNC_ALL);
            t.emit_said(l);
            command();
            // Written, then a target of one slice, by way of home.
            let one = Range { slices: [1, 1], ..level(1, 1) };
            t.state(&colour, level(1, 1), false, true);
            t.bind(&[Bound { tex: colour.clone(), range: one, layout: Layout::Target }]);
            t.settle();
            let first = Range { slices: [0, 1], ..level(1, 1) };
            assert_eq!(left(&t), [(Layout::Written, Layout::Home, Some(first)), (Layout::Written, Layout::Target, Some(one))]);
            t.emit_said(l);
            command();
            // Both halves of a depth texture alike are one, else two.
            let half = |p, layout| Bound { tex: depth.clone(), range: Range { planes: [p, 1], ..Range::whole(&depth) }, layout };
            t.bind(&[half(0, Layout::Depth), half(1, Layout::Depth)]);
            t.settle();
            assert!(left(&t).contains(&(Layout::Home, Layout::Depth, None)));
            t.emit_said(l);
            command();
            t.bind(&[half(0, Layout::DepthRead), half(1, Layout::Depth)]);
            t.settle();
            assert_eq!(left(&t), [(Layout::Depth, Layout::DepthRead, Some(half(0, Layout::Depth).range))]);
            t.emit_said(l);
            command();
            // An abandoned split closes what still waits there.
            t.state(&colour, whole, true, true);
            t.state(&colour, level(2, 1), false, true);
            t.split().finish(l);
        });
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Goes through what a frame does to textures; the debug layer checks every barrier against the ones before it.
    /// Two targets in one heap, written one after the other in each frame: each is what its segment wrote, the last one's texels stay until somebody else's
    /// turn, and when one is written by two segments both keep what is theirs.
    #[test]
    fn targets_that_share_memory_begin_their_turn_once_a_segment() {
        let Some(gpu) = checked_gpu() else { return };
        alias::TEST_ON.set(true);
        let textures = Textures::new(&gpu.device).expect("textures");
        let shape = [3, 0, 0, 0, 1024, 0, 1024, 1 | 1 << 16, 28, 1, 0, 0, TARGET, 0];
        let objects = [0x2000usize, 0x3000];
        let get = || objects.map(|object| textures.of(object, &shape).expect("a target"));
        for (n, t) in get().iter().enumerate() {
            textures.lay_on_pages(objects[n], &[7, 8 + n as u64]);
            assert!(t.shares.is_none(), "memory of its own at first");
            t.watch.is_calm();
            t.watch.begins(alias::now());
        }
        textures.gather_now();
        let both = get();
        let slots = both.each_ref().map(|t| t.shares.as_ref().map(|s| s.slot.clone()));
        let [Some(slot), Some(other)] = slots else {
            // (Resource heap tier 1.)
            return alias::TEST_ON.set(false);
        };
        assert!(Arc::ptr_eq(&slot, &other) && both[0].bytes() >= 4 << 20 && both[1].bytes() == 0, "the heap counts once");

        // SAFETY: a plain creation, and views of live targets in a heap with room for two.
        let (_heap, at) = unsafe {
            let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: 2, ..Default::default() };
            let heap: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&desc).expect("a heap");
            let first = heap.GetCPUDescriptorHandleForHeapStart().ptr;
            let step = gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
            let at = [0, 1].map(|n| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first + n * step });
            both.iter().zip(at).for_each(|(t, at)| gpu.device.CreateRenderTargetView(&t.resource, None, at));
            (heap, at)
        };
        let rows = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 4096 * 1024, D3D12_RESOURCE_FLAG_NONE);
        let colour_of = |n: usize| {
            gpu.copy_rows(&both[n].resource, &rows, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM, [1024, 1024], 4096, false);
            let texels = gpu.read_buffer(&rows, 0, 4096 * 1024);
            let first: [u8; 4] = texels[..4].try_into().unwrap();
            assert!(texels.as_chunks::<4>().0.iter().all(|t| *t == first), "one colour all over");
            first
        };
        // A segment that draws into one; `red`: it clears it first.
        let mut t = Tracker::recording(false);
        let mut segment = |n: usize, red: Option<u8>| {
            gpu.run(|list| {
                t.enter(false);
                t.bind(&[Bound { tex: both[n].clone(), range: Range::whole(&both[n]), layout: Layout::Target }]);
                t.emit_said(list);
                if let Some(red) = red {
                    // SAFETY: a view of a live target in its layout.
                    unsafe { list.ClearRenderTargetView(at[n], &[f32::from(red) / 255.0, 0.0, 0.0, 1.0], None) };
                }
                t.leave();
                t.emit_said(list);
            });
            t.segment();
        };
        for frame in 0..3u8 {
            for n in [0, 1] {
                let red = 10 * frame + n as u8 + 1;
                segment(n, Some(red));
                assert_eq!(colour_of(n), [red, 0, 0, 255]);
            }
            textures.frame();
        }
        assert!(!slot.is_broken() && slot.owner().is_none(), "both were there in the last frame");
        // Alone in it, it finds what it wrote a frame ago.
        segment(1, Some(77));
        textures.frame();
        segment(1, None);
        assert_eq!(colour_of(1), [77, 0, 0, 255]);
        // ... and what another segment of the same frame wrote. But now they part: the one whose texels are there stays.
        segment(1, None);
        assert_eq!(colour_of(1), [77, 0, 0, 255]);
        assert!(slot.is_broken() && slot.owner() == Some(both[1].id));
        textures.part_now();
        assert!(!textures.still(objects[0], both[0].id) && textures.still(objects[1], both[1].id));
        assert_eq!(colour_of(1), [77, 0, 0, 255]);
        let again = textures.of(objects[0], &shape).expect("a target");
        assert!(again.shares.is_none() && again.bytes() >= 4 << 20, "memory of its own again");
        alias::TEST_ON.set(false);
        assert_eq!(alias::tests::but_hints(gpu.complaints()), Vec::<String>::new());
    }

    /// What was read before it was written, copied into, or used by work that says its own barriers, shares no memory.
    #[test]
    fn targets_used_in_other_ways_stay_alone() {
        let Some(gpu) = checked_gpu() else { return };
        alias::TEST_ON.set(true);
        let textures = Textures::new(&gpu.device).expect("textures");
        let depth = [0x2000usize, 0x3000, 0x4000, 0x5000]
            .map(|object| textures.of(object, &[3, 0, 0, 0, 1024, 0, 1024, 1 | 1 << 16, 40, 1, 0, 0, DEPTH, 0]).expect("depth"));
        let calm = |t: &Tex| {
            t.watch.is_calm();
            t.watch.may_share(alias::now())
        };
        let mut t = Tracker::recording(false);
        let bound = |tex: &Arc<Tex>, layout| [Bound { tex: tex.clone(), range: Range::whole(tex), layout }];
        gpu.run(|list| {
            t.enter(false);
            t.bind(&bound(&depth[0], Layout::Depth));
            t.emit_said(list);
            t.bind(&bound(&depth[1], Layout::DepthRead));
            t.emit_said(list);
            t.bind(&bound(&depth[1], Layout::Depth));
            t.emit_said(list);
            t.visit(&depth[2], Range::whole(&depth[2]));
            t.wrote(&depth[2]);
            t.open(&depth[3]);
            t.leave();
            t.emit_said(list);
        });
        assert_eq!(depth.each_ref().map(|t| calm(t)), [true, false, false, false]);
        assert!(depth.iter().all(|t| t.watch.written() != 0), "each may have been written");
        alias::TEST_ON.set(false);
        assert_eq!(alias::tests::but_hints(gpu.complaints()), Vec::<String>::new());
    }

    #[test]
    fn textures_leave_home_and_come_back_with_barriers_the_card_takes() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).expect("textures");
        let colour = texture(&textures, 4, 2, 28, TARGET | UNORDERED);
        let other = texture(&textures, 1, 1, 10, TARGET);
        let depth = texture(&textures, 1, 1, 45, DEPTH);
        let mut t = Tracker::recording(false);
        let target = |tex: &Arc<Tex>, range, layout| Bound { tex: tex.clone(), range, layout };
        let level = |m| Range { mips: [m, 1], slices: [0, 1], planes: [0, 1] };
        let work = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        // (The second time level 3 is written already, so its neighbours change one by one, and level 2 in the barrier that waits for it.)
        // (Unless each part changes once, whatever was said between.)
        for calls in if t.dense { [2, 2] } else { [4, 2] } {
            t.enter(false);
            gpu.run(|l| {
                // (A list of barriers alone is something the debug layer remarks on.)
                // SAFETY: a buffer of ours that outlives the run.
                unsafe { l.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: work.GetGPUVirtualAddress(), Value: 1 }, None) };
                // Shaders write two levels, one is then drawn into and back.
                t.state(&colour, Range { mips: [1, 2], slices: [0, 2], planes: [0, 1] }, true, true);
                t.emit(l);
                assert_eq!((t.layout(&colour, 0), t.layout(&colour, 1), t.layout(&colour, 6)), (Layout::Home, Layout::Written, Layout::Written));
                let planes = |p| Range { mips: [0, 1], slices: [0, 1], planes: [p, 1] };
                let first = [target(&colour, level(1), Layout::Target), target(&depth, planes(0), Layout::DepthRead), target(&depth, planes(1), Layout::Depth)];
                t.bind(&first);
                t.emit(l);
                let before = t.counts.textures;
                t.bind(&first);
                t.emit(l);
                assert_eq!((t.counts.textures, t.layout(&colour, 1)), (before, Layout::Target), "the same targets again cost nothing");
                // The engine reads the level while it is still bound; the next draw takes it back.
                t.state(&colour, level(1), false, true);
                t.emit(l);
                assert_eq!(t.layout(&colour, 1), Layout::Home);
                t.bind(&first);
                t.emit(l);
                assert_eq!(t.layout(&colour, 1), Layout::Target);
                // Another target: the first goes to what was said last, depth stays.
                t.bind(&[target(&other, Range::whole(&other), Layout::Target), first[1].clone(), first[2].clone()]);
                t.emit(l);
                assert_eq!((t.layout(&colour, 1), t.layout(&colour, 2), t.layout(&depth, 0)), (Layout::Home, Layout::Written, Layout::DepthRead));
                t.unbind();
                t.emit(l);
                assert_eq!((t.layout(&other, 0), t.layout(&depth, 1)), (Layout::Home, Layout::Home));
                // Changed twice before a command: one barrier where it is the same part, two calls where it is not.
                let before = (t.counts.emitted, t.counts.textures);
                t.state(&colour, level(2), false, true);
                t.bind(&[target(&colour, level(2), Layout::Target)]);
                t.emit(l);
                assert_eq!((t.counts.emitted - before.0, t.counts.textures - before.1), (1, 1));
                t.unbind();
                t.state(&colour, Range { mips: [1, 3], slices: [0, 1], planes: [0, 1] }, true, true);
                t.visit(&colour, level(2));
                t.emit(l);
                assert_eq!((t.counts.emitted - before.0, t.layout(&colour, 2), t.layout(&colour, 3)), (calls, Layout::Home, Layout::Written));
                t.after_visit(&colour, level(2));
                t.emit(l);
                assert_eq!(t.layout(&colour, 2), Layout::Written);
                t.leave();
                t.emit(l);
            });
            assert!((0..8).all(|i| t.layout(&colour, i) == Layout::Home), "everything is home at the end of a list");
        }
        // The second list began with what shaders write; a new segment does not.
        assert_eq!(t.counts.entered, 1);
        t.segment();
        t.enter(false);
        assert!(t.pending.changes.is_empty() && !t.waits.none());
        // Without a list only the wish is noted.
        t.state(&colour, level(3), true, false);
        assert!(t.pending.changes.is_empty());
        t.enter(false);
        assert_eq!(t.pending.changes.len(), 1);
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    /// Over a split of the engine's list textures stay where they are, and what waited in the first list waits in the second.
    #[test]
    fn over_a_split_textures_stay_where_they_are() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).expect("textures");
        let colour = texture(&textures, 4, 1, 28, TARGET | UNORDERED);
        let level = |m| Range { mips: [m, 1], slices: [0, 1], planes: [0, 1] };
        let work = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        // SAFETY: a buffer of ours that outlives the run. (A list of barriers alone is something the debug layer remarks on.)
        let write = |l: &ID3D12GraphicsCommandList7| unsafe { l.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: work.GetGPUVirtualAddress(), Value: 1 }, None) };
        let mut t = Tracker::recording(false);
        t.enter(true);
        assert!(t.waits.none(), "the list before waited for everything");
        gpu.run(|l| {
            write(l);
            t.state(&colour, level(1), true, true);
            t.emit(l);
            t.state(&colour, level(2), true, true);
        });
        t.carry();
        t.enter(true);
        assert!(t.carried() && !t.emitted() && t.pending.changes.len() == 1);
        assert_eq!((t.layout(&colour, 1), t.layout(&colour, 2)), (Layout::Written, Layout::Written));
        gpu.run(|l| {
            write(l);
            t.emit(l);
            assert!(t.emitted());
            t.leave();
            assert!(!t.carried() && !t.waits.none());
            t.emit(l);
        });
        assert!((0..4).all(|i| t.layout(&colour, i) == Layout::Home));
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    #[test]
    fn a_wait_carries_twinned_and_in_place_textures_only_at_home() {
        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).unwrap();
        let depth = texture(&textures, 1, 1, 53, DEPTH | UNORDERED);
        let memory = vec![0u64; 4096];
        let shape = [3, 0, 0, 0, 8, 0, 8, 1 | 1 << 16, 28, 1, 0, 0x100, TARGET, 0];
        let object = crate::render::resources::tests::plain(shape, memory.as_ptr() as u64);
        let read = textures.of(object, &shape).expect("a texture");
        assert!(read.in_place.is_some());
        let target = [Bound { tex: read.clone(), range: Range::whole(&read), layout: Layout::Target }];
        let work = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: a buffer of ours that outlives the run.
        let write = |l: &ID3D12GraphicsCommandList7| unsafe { l.WriteBufferImmediate(1, &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: work.GetGPUVirtualAddress(), Value: 1 }, None) };
        let mut t = Tracker::recording(false);
        t.enter(true);
        gpu.run(|l| {
            write(l);
            t.state(&depth, Range::whole(&depth), true, true);
            assert!(!t.can_wait(), "a handover is pending");
            t.emit(l);
            assert!(t.states[&depth.id].twins.is_some());
            assert!(!t.can_wait(), "the twin has the texels");
            t.state(&depth, Range::whole(&depth), false, true);
            assert!(!t.can_wait(), "the way back is pending");
            t.emit(l);
            assert!(t.can_wait(), "a texture with twins at home");

            t.bind(&target);
            t.emit(l);
            assert!(!t.can_wait(), "read in place and drawn into");
            t.unbind();
            t.emit(l);
            assert!(t.can_wait(), "read in place and at home");
        });
        t.carry();
        assert_eq!(t.written().iter().map(|t| t.id).collect::<Vec<_>>(), [read.id]);
        gpu.run(|l| {
            write(l);
            t.split().finish(l);
        });
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The card has no depth texture that shaders write: the texels go to another one, and come back when something else is next.
    #[test]
    fn what_shaders_write_of_a_depth_texture_goes_there_and_comes_back() {
        const ROW: u64 = 256;
        const SLICE: u64 = 64 * ROW;
        let Some(gpu) = checked_gpu() else { return };
        let device = &gpu.device;
        let textures = Textures::new(device).expect("textures");
        let tex = texture(&textures, 1, 3, 53, DEPTH | UNORDERED);
        let twin = tex.viewed(true, 0).expect("one for shaders to write");
        let bytes = crate::render::testgpu::committed(device, D3D12_HEAP_TYPE_DEFAULT, 6 * SLICE, D3D12_RESOURCE_FLAG_NONE);
        let texels: Vec<u8> = (0..3 * SLICE / 2).flat_map(|i| ((i * 37 + 11) as u16).to_le_bytes()).collect();
        gpu.write_buffer(&bytes, 0, &texels);
        let slice = |s| Range { mips: [0, 1], slices: [s, 1], planes: [0, 1] };
        let lent = |r: &ID3D12Resource| std::mem::ManuallyDrop::new(Some(r.clone()));
        let texel_side = |s: u32| D3D12_TEXTURE_COPY_LOCATION {
            pResource: lent(&tex.resource),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: s },
        };
        let byte_side = |at: u64| D3D12_TEXTURE_COPY_LOCATION {
            pResource: lent(&bytes),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: at,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(53), Width: 64, Height: 64, Depth: 1, RowPitch: ROW as u32 },
                },
            },
        };
        // Views of what shaders write, one for each slice: where the processor finds them, and where the card does.
        // SAFETY: heaps of our own, views of a live texture.
        let (seen, plain, step) = unsafe {
            let heap = |flags| -> ID3D12DescriptorHeap {
                let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 3, Flags: flags, NodeMask: 0 };
                device.CreateDescriptorHeap(&desc).expect("a heap")
            };
            let (seen, plain) = (heap(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE), heap(D3D12_DESCRIPTOR_HEAP_FLAG_NONE));
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            for s in 0..3 {
                let asked = [57, 5, 0, s, 1, 0, 0, 0, 0, 0];
                let (w, _) = tex.view(Some(&asked), true).expect("a view for shaders to write");
                let w = crate::render::textures::as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>(&w);
                for h in [&seen, &plain] {
                    let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: h.GetCPUDescriptorHandleForHeapStart().ptr + (s * step) as usize };
                    device.CreateUnorderedAccessView(&tex.viewed(true, 0).unwrap(), None, Some(&w), at);
                }
            }
            (seen, plain, step)
        };
        let write = |l: &ID3D12GraphicsCommandList7, s: u32, value: u32| {
            // SAFETY: the views just made; the heap stays until the work is done.
            unsafe {
                l.SetDescriptorHeaps(&[Some(seen.clone())]);
                let card = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: seen.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(s * step) };
                let here = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: plain.GetCPUDescriptorHandleForHeapStart().ptr + (s * step) as usize };
                l.ClearUnorderedAccessViewUint(card, here, &twin, &[value; 4], &[]);
            }
        };
        let mut t = Tracker::recording(false);
        t.enter(false);
        gpu.run(|l| {
            t.emit(l);
            // SAFETY: whole slices, both sides at home.
            (0..3).for_each(|s| unsafe { l.CopyTextureRegion(&texel_side(s), 0, 0, 0, &byte_side(u64::from(s) * SLICE), None) });
            t.memory();
            // Slice 1: from home and home again.
            t.state(&tex, slice(1), true, true);
            t.emit(l);
            assert_eq!((t.counts.handed, t.layout(&tex, 1), t.layout(&tex, 0)), (1, Layout::Written, Layout::Home));
            write(l, 1, 0x1234);
            // Said twice before a command, there and back: nothing to do.
            t.state(&tex, slice(1), false, true);
            t.state(&tex, slice(1), true, true);
            t.memory();
            t.emit(l);
            assert_eq!(t.counts.handed, 1);
            t.state(&tex, slice(1), false, true);
            // Slice 2: a target, then written, then a target again, and home with the list's end.
            let target = [Bound { tex: tex.clone(), range: slice(2), layout: Layout::Depth }];
            t.bind(&target);
            t.emit(l);
            t.unbind();
            t.state(&tex, slice(2), true, true);
            t.emit(l);
            write(l, 2, 0x4321);
            t.state(&tex, slice(2), false, false);
            t.bind(&target);
            t.emit(l);
            assert_eq!((t.counts.handed, t.layout(&tex, 2)), (4, Layout::Depth));
            t.leave();
            t.emit(l);
        });
        let read_back = || {
            gpu.run(|l| {
                // SAFETY: as above.
                (0..3).for_each(|s| unsafe { l.CopyTextureRegion(&byte_side((3 + u64::from(s)) * SLICE), 0, 0, 0, &texel_side(s), None) });
            });
            let all = gpu.read_buffer(&bytes, 3 * SLICE, 3 * SLICE);
            // (Of each row what the texture has: 128 bytes.)
            move |s: u64, y: u64| all[(s * SLICE + y * ROW) as usize..][..128].to_vec()
        };
        let of = |value: u16| value.to_le_bytes().repeat(64);
        let row = read_back();
        for y in [0, 63] {
            assert_eq!(row(0, y), texels[(y * ROW) as usize..][..128], "nobody wrote the first slice");
            assert_eq!((row(1, y), row(2, y)), (of(0x1234), of(0x4321)));
        }
        // On a compute queue too.
        // SAFETY: objects of our own; the wait returns when the queue is done.
        unsafe {
            let queue: ID3D12CommandQueue =
                device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, ..Default::default() }).expect("a queue");
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_COMPUTE).expect("an allocator");
            let l: ID3D12GraphicsCommandList7 = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_COMPUTE, &allocator, None).expect("a list");
            t.segment();
            t.enter(false);
            t.state(&tex, slice(0), true, true);
            t.emit(&l);
            write(&l, 0, 0x777);
            t.leave();
            t.emit(&l);
            l.Close().expect("closed");
            queue.ExecuteCommandLists(&[Some(windows::core::Interface::cast(&l).expect("a list"))]);
            let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).expect("a fence");
            queue.Signal(&fence, 1).expect("a signal");
            fence.SetEventOnCompletion(1, Default::default()).expect("done");
        }
        let row = read_back();
        assert_eq!((row(0, 0), row(0, 63), row(1, 5), row(2, 5)), (of(0x777), of(0x777), of(0x1234), of(0x4321)));
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    /// What shaders write in place of a depth texture comes in the middle of a list, goes when nobody needed it for long, and comes again. At no time is
    /// the card told that shaders write the depth texture itself, and its texels are always what was written last.
    #[test]
    fn what_shaders_write_comes_and_goes_and_the_texels_stay() {
        const ROW: u64 = 256;
        /// More frames than twins are ever kept idle.
        const LONG: u64 = 1 << 16;
        let Some(gpu) = checked_gpu() else { return };
        let device = &gpu.device;
        let textures = Textures::thrifty(device, true, true).expect("textures");
        let tex = textures.of(1, &[3, 0, 0, 0, 64, 0, 64, 1 | 1 << 16, 53, 1, 0, 0, DEPTH | UNORDERED, 0]).expect("a texture");
        let whole = Range::whole(&tex);
        let bytes = crate::render::testgpu::committed(device, D3D12_HEAP_TYPE_DEFAULT, 64 * ROW, D3D12_RESOURCE_FLAG_NONE);
        let lent = |r: &ID3D12Resource| std::mem::ManuallyDrop::new(Some(r.clone()));
        let texels = || {
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: lent(&tex.resource),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(53);
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: lent(&bytes),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: 64, Height: 64, Depth: 1, RowPitch: ROW as u32 },
                    },
                },
            };
            // SAFETY: the whole of a texture at home, into a buffer of ours.
            gpu.run(|l| unsafe { l.CopyTextureRegion(&to, 0, 0, 0, &from, None) });
            let all = gpu.read_buffer(&bytes, 0, 64 * ROW);
            let mut each = all.chunks(ROW as usize).flat_map(|row| row[..128].as_chunks::<2>().0).map(|b| u16::from_le_bytes(*b));
            let first = each.next().unwrap();
            assert!(each.all(|t| t == first));
            first
        };
        let heaps = std::cell::RefCell::new(Vec::new());
        let write = |l: &ID3D12GraphicsCommandList7, value: u32| {
            let twin = tex.viewed(true, 0).expect("something to write");
            let (w, _) = tex.view(None, true).expect("a view for shaders to write");
            let w = crate::render::textures::as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>(&w);
            // SAFETY: heaps of our own that stay until the end, a view of a live texture in both.
            unsafe {
                let [seen, plain] = [D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, D3D12_DESCRIPTOR_HEAP_FLAG_NONE].map(|flags| -> ID3D12DescriptorHeap {
                    let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1, Flags: flags, NodeMask: 0 };
                    let h: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc).expect("a heap");
                    device.CreateUnorderedAccessView(&twin, None, Some(&w), h.GetCPUDescriptorHandleForHeapStart());
                    h
                });
                l.SetDescriptorHeaps(&[Some(seen.clone())]);
                l.ClearUnorderedAccessViewUint(seen.GetGPUDescriptorHandleForHeapStart(), plain.GetCPUDescriptorHandleForHeapStart(), &twin, &[value; 4], &[]);
                heaps.borrow_mut().extend([seen, plain]);
            }
        };

        let mut t = Tracker::recording(false);
        t.enter(false);
        // Nothing is there for them to write: it stays at home, and the card hears nothing.
        t.state(&tex, whole, true, true);
        assert_eq!((t.pending.changes.len(), t.layout(&tex, 0), tex.twins().is_none()), (0, Layout::Home, true));
        gpu.run(|l| {
            t.bind(&[Bound { tex: tex.clone(), range: whole, layout: Layout::Depth }]);
            t.emit(l);
            t.unbind();
            // The way home waits, and then it is to be written: both become one way, over to what came between the two.
            t.state(&tex, whole, false, true);
            assert!(textures.to_write(1, &tex));
            t.state(&tex, whole, true, true);
            assert!(t.pending.changes.iter().any(Change::hands_over), "{:?}", t.pending.changes);
            t.emit(l);
            assert_eq!((t.counts.handed, t.layout(&tex, 0)), (1, Layout::Written));
            write(l, 0x1234);
            t.leave();
            t.emit(l);
        });
        assert_eq!(texels(), 0x1234);

        // Whoever says something of them has them: the segment, and the end of a list that was split.
        textures.starve(LONG);
        assert!(tex.twins().is_some());
        let split = t.split();
        t.segment();
        textures.starve(LONG);
        assert!(tex.twins().is_some());
        drop(split);
        textures.starve(LONG);
        assert!(tex.twins().is_none());
        assert_eq!(texels(), 0x1234);

        // Others come, and have the texels before anybody writes.
        t.enter(false);
        assert!(textures.to_write(1, &tex));
        gpu.run(|l| {
            t.state(&tex, whole, true, true);
            t.emit(l);
            t.state(&tex, whole, false, true);
            t.emit(l);
            t.leave();
            t.emit(l);
        });
        assert_eq!((texels(), t.counts.handed), (0x1234, 3 + 1));
        t.segment();
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// Depth with a stencil: compute programs write each half on its own, and the other one keeps what it has.
    #[test]
    fn both_halves_of_depth_with_a_stencil_go_there_and_come_back() {
        const ROW: u64 = 256;
        const PART: u64 = 64 * ROW;
        let Some(gpu) = checked_gpu() else { return };
        let device = &gpu.device;
        let textures = Textures::new(device).expect("textures");
        // Two slices; the parts in the buffer as the texture numbers them: depth, depth, stencil, stencil.
        let tex = texture(&textures, 1, 2, 118, DEPTH | UNORDERED);
        let bytes = crate::render::testgpu::committed(device, D3D12_HEAP_TYPE_DEFAULT, 8 * PART, D3D12_RESOURCE_FLAG_NONE);
        let mut first = vec![0u8; 4 * PART as usize];
        for i in 0..2 * PART as usize / 4 {
            first[4 * i..][..4].copy_from_slice(&((i % 9973) as f32 / 9973.0).to_le_bytes());
        }
        for (i, b) in first[2 * PART as usize..].iter_mut().enumerate() {
            *b = if i % 256 < 64 { (i * 7 / 3) as u8 } else { 0 };
        }
        gpu.write_buffer(&bytes, 0, &first);
        let lent = |r: &ID3D12Resource| std::mem::ManuallyDrop::new(Some(r.clone()));
        let texels = |part: u32| D3D12_TEXTURE_COPY_LOCATION {
            pResource: lent(&tex.resource),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: part },
        };
        let place = |at: u64, part: u32| D3D12_TEXTURE_COPY_LOCATION {
            pResource: lent(&bytes),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: at + u64::from(part) * PART,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(if part < 2 { 39 } else { 60 }),
                        Width: 64,
                        Height: 64,
                        Depth: 1,
                        RowPitch: ROW as u32,
                    },
                },
            },
        };
        // The views compute programs write through: 16-bit numbers and bytes, as the engine asks for them.
        // SAFETY: heaps of our own, views of a live texture.
        let (seen, plain, step) = unsafe {
            let heap = |flags| -> ID3D12DescriptorHeap {
                let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 4, Flags: flags, NodeMask: 0 };
                device.CreateDescriptorHeap(&desc).expect("a heap")
            };
            let (seen, plain) = (heap(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE), heap(D3D12_DESCRIPTOR_HEAP_FLAG_NONE));
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            for part in 0..4 {
                let (slice, plane) = (part % 2, part / 2);
                let (w, of) = tex.view(Some(&[[56, 62][plane as usize], 5, 0, slice, 1, plane, 0, 0, 0, 0]), true).expect("a view");
                assert_eq!(of.plane, plane);
                let w = crate::render::textures::as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>(&w);
                for h in [&seen, &plain] {
                    let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: h.GetCPUDescriptorHandleForHeapStart().ptr + (part * step) as usize };
                    device.CreateUnorderedAccessView(&tex.viewed(true, plane).unwrap(), None, Some(&w), at);
                }
            }
            (seen, plain, step)
        };
        // A kind of light, as the engine writes it down and compares it, and bits beside it.
        let kind = |k: u32| k as f32 * 1.525_902_2e-5;
        let write = |l: &ID3D12GraphicsCommandList7, part: u32, value: u32| {
            // SAFETY: the views just made; the heap stays until the work is done.
            unsafe {
                l.SetDescriptorHeaps(&[Some(seen.clone())]);
                let card = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: seen.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(part * step) };
                let here = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: plain.GetCPUDescriptorHandleForHeapStart().ptr + (part * step) as usize };
                if part < 2 {
                    l.ClearUnorderedAccessViewFloat(card, here, &tex.viewed(true, 0).unwrap(), &[kind(value); 4], &[]);
                } else {
                    l.ClearUnorderedAccessViewUint(card, here, &tex.viewed(true, 1).unwrap(), &[value; 4], &[]);
                }
            }
        };
        let read_back = || {
            gpu.run(|l| {
                // SAFETY: whole parts, both sides at home.
                (0..4).for_each(|p| unsafe { l.CopyTextureRegion(&place(4 * PART, p), 0, 0, 0, &texels(p), None) });
            });
            let all = gpu.read_buffer(&bytes, 4 * PART, 4 * PART);
            // (Of each row what the part has.)
            move |part: usize, y: usize| all[part * PART as usize + y * ROW as usize..][..if part < 2 { 256 } else { 64 }].to_vec()
        };
        let before = |part: usize, y: usize| first[part * PART as usize + y * ROW as usize..][..if part < 2 { 256 } else { 64 }].to_vec();
        let depth = |k: u32| kind(k).to_le_bytes().repeat(64);
        let mut t = Tracker::recording(false);
        t.enter(false);
        gpu.run(|l| {
            t.emit(l);
            // SAFETY: whole parts, both sides at home.
            (0..4).for_each(|p| unsafe { l.CopyTextureRegion(&texels(p), 0, 0, 0, &place(0, p), None) });
            t.memory();
            // The stencil of the second slice alone, then both halves of the first.
            t.state(&tex, Range { mips: [0, 1], slices: [1, 1], planes: [1, 1] }, true, true);
            t.emit(l);
            assert_eq!((t.counts.handed, t.layout(&tex, 3), t.layout(&tex, 1)), (1, Layout::Written, Layout::Home));
            write(l, 3, 0x85);
            t.state(&tex, Range { mips: [0, 1], slices: [0, 1], planes: [0, 2] }, true, true);
            t.emit(l);
            write(l, 0, 3);
            write(l, 2, 7);
            t.leave();
            t.emit(l);
        });
        let row = read_back();
        for y in [0, 31, 63] {
            assert_eq!((row(0, y), row(2, y)), (depth(3), vec![7; 64]), "row {y}: both halves written");
            assert_eq!((row(1, y), row(3, y)), (before(1, y), vec![0x85; 64]), "row {y}: the stencil alone");
        }
        // All of it at once, of which one part is written, on its way to be a target that is only compared.
        t.segment();
        t.enter(false);
        gpu.run(|l| {
            t.state(&tex, Range::whole(&tex), true, true);
            t.emit(l);
            write(l, 1, 254);
            t.state(&tex, Range::whole(&tex), false, false);
            t.bind(&[Bound { tex: tex.clone(), range: Range::whole(&tex), layout: Layout::DepthRead }]);
            t.emit(l);
            assert_eq!(t.layout(&tex, 1), Layout::DepthRead);
            t.leave();
            t.emit(l);
        });
        let row = read_back();
        for y in [0, 63] {
            assert_eq!((row(0, y), row(1, y), row(2, y), row(3, y)), (depth(3), depth(254), vec![7; 64], vec![0x85; 64]), "row {y}");
        }
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    /// Of a program that is known to write all of a depth texture nothing is brought to where it writes, and what one leaves alone stays behind.
    #[test]
    fn what_a_dispatch_is_known_to_do_saves_copies_and_changes_nothing() {
        const PART: u64 = 64 * 256;
        let Some(gpu) = checked_gpu() else { return };
        let device = &gpu.device;
        let textures = Textures::new(device).expect("textures");
        let tex = texture(&textures, 1, 1, 118, DEPTH | UNORDERED);
        let bytes = crate::render::testgpu::committed(device, D3D12_HEAP_TYPE_DEFAULT, 2 * PART, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: heaps of our own, views of live textures.
        let (seen, plain, step) = unsafe {
            let heap = |flags| -> ID3D12DescriptorHeap {
                let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 2, Flags: flags, NodeMask: 0 };
                device.CreateDescriptorHeap(&desc).expect("a heap")
            };
            let (seen, plain) = (heap(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE), heap(D3D12_DESCRIPTOR_HEAP_FLAG_NONE));
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
            for (plane, format) in [(0, 0), (1, 62)] {
                let (w, part) = tex.view(Some(&[format, 4, 0, plane, 0, 0, 0, 0, 0, 0]), true).expect("a view for shaders to write");
                assert_eq!(part.plane, plane);
                let w = crate::render::textures::as_desc::<D3D12_UNORDERED_ACCESS_VIEW_DESC, 10>(&w);
                for h in [&seen, &plain] {
                    let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: h.GetCPUDescriptorHandleForHeapStart().ptr + (plane * step) as usize };
                    device.CreateUnorderedAccessView(&tex.viewed(true, plane).unwrap(), None, Some(&w), at);
                }
            }
            (seen, plain, step)
        };
        let write = |l: &ID3D12GraphicsCommandList7, plane: u32, value: u32| {
            // SAFETY: the views just made; the heap stays until the work is done.
            unsafe {
                l.SetDescriptorHeaps(&[Some(seen.clone())]);
                let card = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: seen.GetGPUDescriptorHandleForHeapStart().ptr + u64::from(plane * step) };
                let here = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: plain.GetCPUDescriptorHandleForHeapStart().ptr + (plane * step) as usize };
                let bits = if plane == 0 { (value as f32 / 256.0).to_bits() } else { value };
                l.ClearUnorderedAccessViewUint(card, here, &tex.viewed(true, plane).unwrap(), &[bits; 4], &[]);
            }
        };
        let has = || {
            gpu.run(|l| {
                for plane in 0..2 {
                    let side = |r: &ID3D12Resource, to: Option<D3D12_PLACED_SUBRESOURCE_FOOTPRINT>| D3D12_TEXTURE_COPY_LOCATION {
                        pResource: std::mem::ManuallyDrop::new(Some(r.clone())),
                        Type: if to.is_some() { D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT } else { D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX },
                        Anonymous: to.map_or(D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: plane }, |placed| D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: placed }),
                    };
                    let format = windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT(if plane == 0 { 39 } else { 60 });
                    let place = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: u64::from(plane) * PART,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: 64, Height: 64, Depth: 1, RowPitch: 256 },
                    };
                    // SAFETY: whole parts, both sides at home.
                    unsafe { l.CopyTextureRegion(&side(&bytes, Some(place)), 0, 0, 0, &side(&tex.resource, None), None) };
                }
            });
            let (d, s) = (gpu.read_buffer(&bytes, 0, PART), gpu.read_buffer(&bytes, PART, PART));
            assert!((0..64).all(|y| d[y * 256..][..256] == d[..4].repeat(64)[..] && s[y * 256..][..64] == [s[0]; 64]), "all alike");
            ((f32::from_le_bytes([d[0], d[1], d[2], d[3]]) * 256.0) as u32, u32::from(s[0]))
        };
        let (mut t, whole) = (Tracker::recording(false), Range::whole(&tex));
        // What it is said to do, what is copied to the twins for it, which planes are theirs then, what it writes, and what is there in the end.
        use Writes::{All, Nothing, Some as Part};
        let all = [
            ([Part, Part], 1, [true, true], [Some(3), Some(7)], (3, 7)),
            ([Part, Nothing], 1, [true, false], [Some(9), None], (9, 7)),
            ([Nothing, Part], 1, [false, true], [None, Some(8)], (9, 8)),
            ([All, All], 0, [true, true], [Some(11), Some(5)], (11, 5)),
            ([All, Nothing], 0, [true, false], [Some(12), None], (12, 5)),
            ([Part, All], 1, [true, true], [None, Some(6)], (12, 6)),
            ([Nothing, Nothing], 1, [true, true], [None, None], (12, 6)),
        ];
        for (does, copied, theirs, writes, then) in all {
            for more in [false, true] {
                t.segment();
                t.enter(false);
                let before = t.counts.handed;
                gpu.run(|l| {
                    t.state(&tex, whole, true, true);
                    t.does(&tex, does);
                    t.emit_said(l);
                    assert_eq!(t.counts.handed - before, copied, "{does:?}");
                    assert_eq!([0, 1].map(|i| t.layout(&tex, i) == Layout::Written), theirs, "{does:?}");
                    (0..2).filter_map(|p| Some((p, writes[p as usize]?))).for_each(|(p, value)| write(l, p, value));
                    if more {
                        // Another one comes that may write either.
                        t.others();
                        t.memory();
                        t.emit_said(l);
                        assert_eq!([0, 1].map(|i| t.layout(&tex, i)), [Layout::Written; 2], "{does:?}");
                    }
                    t.state(&tex, whole, false, true);
                    t.emit_said(l);
                    t.leave();
                    t.emit(l);
                });
                assert_eq!(has(), then, "{does:?}, more: {more}");
            }
        }
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    /// The layouts the barriers that wait go to, as the card is told them.
    fn told(t: &Tracker) -> Vec<D3D12_BARRIER_LAYOUT> {
        t.pending.changes.iter().map(|c| c.ordinary(t.scope_home).LayoutAfter).collect()
    }

    /// AMD's cards unpack a whole target or depth on its way to `COMMON`, which only other queues than the graphics queue need.
    #[test]
    fn targets_and_depth_rest_in_the_graphics_queues_own_layout_where_there_is_no_other_queue() {
        let Some(gpu) = Gpu::get() else { return };
        for (one, rest) in [(true, D3D12_BARRIER_LAYOUT_DIRECT_QUEUE_COMMON), (false, D3D12_BARRIER_LAYOUT_COMMON)] {
            let textures = Textures::new(&gpu.device).expect("textures").on_one_queue(one);
            let colour = texture(&textures, 1, 1, 28, TARGET | UNORDERED);
            let depth = texture(&textures, 1, 1, 45, DEPTH);
            let mut t = Tracker::default();
            let whole = |tex: &Arc<Tex>, layout| Bound { tex: tex.clone(), range: Range::whole(tex), layout };
            t.bind(&[whole(&colour, Layout::Target), whole(&depth, Layout::Depth)]);
            t.forget();
            t.unbind();
            assert_eq!(told(&t), [rest; 2], "one queue: {one}");
        }
    }

    /// What only shaders write is not packed that way, and the files' kind of texture is copied to on other queues.
    #[test]
    fn what_is_no_target_rests_in_the_layout_for_all_queues() {
        let Some(gpu) = Gpu::get() else { return };
        let textures = Textures::new(&gpu.device).expect("textures").on_one_queue(true);
        let written = texture(&textures, 1, 1, 28, UNORDERED);
        let mut t = Tracker::default();
        t.state(&written, Range::whole(&written), true, true);
        t.forget();
        t.state(&written, Range::whole(&written), false, true);
        assert_eq!(told(&t), [D3D12_BARRIER_LAYOUT_COMMON]);
    }

    /// AMD's and NVIDIA's libraries, and passes of ours, begin with a texture in `COMMON` and leave it there.
    #[test]
    fn work_that_says_its_own_barriers_finds_textures_in_the_layout_for_all_queues() {
        let Some(gpu) = Gpu::get() else { return };
        let textures = Textures::new(&gpu.device).expect("textures").on_one_queue(true);
        let colour = texture(&textures, 1, 1, 28, TARGET | UNORDERED);
        let depth = texture(&textures, 1, 1, 45, DEPTH);
        let mut t = Tracker::default();
        t.enter(true);
        gpu.run(|l| {
            t.bind(&[Bound { tex: colour.clone(), range: Range::whole(&colour), layout: Layout::Target }]);
            t.emit(l);
            t.open(&colour);
            t.open(&depth);
            assert_eq!(told(&t), [D3D12_BARRIER_LAYOUT_COMMON; 2]);
            t.emit(l);
            use crate::render::passes::{Is, turn};
            turn(l, &colour.resource, Is::Home, Is::Written);
            turn(l, &colour.resource, Is::Written, Is::Home);
            turn(l, &depth.resource, Is::Home, Is::Read);
            turn(l, &depth.resource, Is::Read, Is::Home);
            t.after_visit(&colour, Range::whole(&colour));
            t.after_visit(&depth, Range::whole(&depth));
            t.memory();
            t.leave();
            t.emit(l);
            assert_eq!((t.layout(&colour, 0), t.layout(&depth, 0)), (Layout::Home, Layout::Home));
            t.enter(true);
            t.bind(&[Bound { tex: colour.clone(), range: Range::whole(&colour), layout: Layout::Target }]);
            t.emit(l);
            t.leave();
            t.emit(l);
        });
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    /// Neural rendering and Frame Warp are given the title's own finished picture in the window's list, which no tracker follows.
    #[test]
    fn a_present_lays_the_titles_picture_open_for_who_takes_no_other_layout() {
        let Some(gpu) = Gpu::get() else { return };
        for one in [true, false] {
            let textures = Textures::new(&gpu.device).expect("textures").on_one_queue(one);
            let picture = texture(&textures, 1, 1, 28, TARGET);
            let mut t = Tracker::default();
            let drawn = |t: &mut Tracker, l: &ID3D12GraphicsCommandList7| {
                t.enter(true);
                t.bind(&[Bound { tex: picture.clone(), range: Range::whole(&picture), layout: Layout::Target }]);
                t.emit(l);
                t.leave();
                t.emit(l);
            };
            let [from, to] = [(); 2].map(|()| crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_NONE));
            // SAFETY: an open list; the buffers live until it has run.
            let work = |l: &ID3D12GraphicsCommandList7| unsafe { l.CopyBufferRegion(&to, 0, &from, 0, 256) };
            gpu.run(|l| {
                drawn(&mut t, l);
                work(l);
            });
            gpu.run(|l| {
                use crate::render::generate::{Lie, turn};
                work(l);
                lay_open(l, &picture, true);
                // SAFETY: an open list; the picture lives until it has run.
                unsafe {
                    turn(l, &[&picture.resource], Lie::Home, Lie::Read);
                    turn(l, &[&picture.resource], Lie::Read, Lie::Home);
                }
                lay_open(l, &picture, false);
            });
            gpu.run(|l| {
                drawn(&mut t, l);
                work(l);
            });
            let said = gpu.complaints();
            assert!(said.is_empty(), "one queue: {one}: {}", said.join(" | "));
        }
    }

    /// Its twins have the texels until then.
    #[test]
    fn depth_that_shaders_wrote_is_handed_back_before_work_that_says_its_own_barriers() {
        let Some(gpu) = Gpu::get() else { return };
        for one in [true, false] {
            let textures = Textures::new(&gpu.device).expect("textures").on_one_queue(one);
            let depth = texture(&textures, 1, 1, 118, DEPTH | UNORDERED);
            assert!(depth.twins().is_some());
            let mut t = Tracker::default();
            t.enter(true);
            gpu.run(|l| {
                t.state(&depth, Range::whole(&depth), true, true);
                t.emit(l);
                let handed = t.counts.handed;
                t.open(&depth);
                t.emit(l);
                assert!(t.counts.handed > handed, "one queue: {one}");
                use crate::render::passes::{Is, turn};
                turn(l, &depth.resource, Is::Home, Is::Read);
                turn(l, &depth.resource, Is::Read, Is::Home);
                t.after_visit(&depth, Range::whole(&depth));
                t.memory();
                t.leave();
                t.emit(l);
            });
            let said = gpu.complaints();
            assert!(said.is_empty(), "one queue: {one}: {}", said.join(" | "));
        }
    }

    /// Where the books are kept changes no barrier: inline subresource layouts and stack global barriers emit the exact same calls.
    #[test]
    fn the_same_barriers_come_from_books_in_place() {
        assert!(barriers_in_place_word(None, None));
        assert!(!barriers_in_place_word(Some("0"), None));
        assert!(!barriers_in_place_word(Some("off"), Some("1")));
        assert!(!barriers_in_place_word(None, Some("0")));
        assert!(barriers_in_place_word(Some("1"), Some("0")));

        let Some(gpu) = checked_gpu() else { return };
        let textures = Textures::new(&gpu.device).expect("textures");
        let all = [
            texture(&textures, 1, 1, 28, TARGET | UNORDERED),
            texture(&textures, 4, 2, 28, TARGET | UNORDERED),
            texture(&textures, 1, 2, 53, DEPTH | UNORDERED),
            texture(&textures, 1, 1, 45, DEPTH),
            texture(&textures, 6, 4, 10, TARGET | UNORDERED),
        ];
        let work = crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 256, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let run = |in_place: bool| {
            let mut t = Tracker { in_place: InPlace(in_place), ..Tracker::recording(false) };
            let mut last = 7u32;
            let mut any = |n: u32| {
                last = last.wrapping_mul(0x915f_77f5).wrapping_add(0x3c6e_f35f);
                (last >> 16) % n
            };
            PUT.take();
            let mut heap_small = 0;
            let mut heap_large = 0;
            for _ in 0..12 {
                t.segment();
                for _ in 0..1 + any(3) {
                    t.enter(any(2) == 0);
                    gpu.run(|l| {
                        // SAFETY: a buffer of ours that outlives the run.
                        unsafe {
                            l.WriteBufferImmediate(
                                1,
                                &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: work.GetGPUVirtualAddress(), Value: 1 },
                                None,
                            );
                        }
                        for _ in 0..40 {
                            let tex = &all[any(5) as usize];
                            let [mips, slices, planes] = shape(tex);
                            let mut some = |of: u32| {
                                let first = any(of);
                                [first, 1 + any(of - first)]
                            };
                            let range = Range { mips: some(mips), slices: some(slices), planes: [0, planes] };
                            let one = Range { mips: [range.mips[0], 1], slices: [range.slices[0], 1], planes: [0, 1] };
                            match any(8) {
                                0..3 => t.state(tex, range, any(2) == 0, true),
                                3 => t.bind(&[]),
                                4 | 5 => {
                                    let depth = tex.id == all[3].id || tex.id == all[2].id;
                                    let layout = if !depth { Layout::Target } else if any(2) == 0 { Layout::Depth } else { Layout::DepthRead };
                                    t.bind(&[Bound { tex: tex.clone(), range: one, layout }]);
                                }
                                6 => {
                                    t.visit(tex, range);
                                    t.emit(l);
                                    t.after_visit(tex, range);
                                }
                                _ => t.memory(),
                            }
                            if any(3) == 0 {
                                t.emit_said(l);
                                // SAFETY: as above.
                                unsafe {
                                    l.WriteBufferImmediate(
                                        1,
                                        &D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: work.GetGPUVirtualAddress(), Value: 1 },
                                        None,
                                    );
                                }
                            }
                        }
                        heap_small += t.states.values().filter(|s| s.now.is_heap() && s.now.len() <= FEW).count();
                        heap_large += t.states.values().filter(|s| s.now.is_heap() && s.now.len() > FEW).count();
                        t.leave();
                        t.emit(l);
                    });
                }
            }
            (PUT.take(), heap_small, heap_large, t.globals.capacity(), t.counts.textures)
        };
        let (before, now) = (run(false), run(true));
        assert!(before.0.len() > 200 && before.4 > 500, "{} calls, {} changes", before.0.len(), before.4);
        assert_eq!(before.0.len(), now.0.len());
        before.0.iter().zip(&now.0).enumerate().for_each(|(n, (a, b))| assert_eq!(a, b, "call {n}"));
        assert!(before.1 > 0 && now.1 == 0, "small textures on heap: {} vs {}", before.1, now.1);
        assert!(now.2 > 0, ">FEW subresource texture spills to heap cleanly");
        assert!(before.3 > 0 && now.3 == 0, "global barrier heap capacity: {} vs {}", before.3, now.3);
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}
