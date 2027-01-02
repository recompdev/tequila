//! In what detail each tree is drawn: one of its four meshes, its flat picture, or not at all.
//!
//! The card decides that itself, for a group of trees at a time (`CS_Tree_BatchCull`), and tells nobody. But all it goes by lies in memory the
//! processor can read: where each tree stands, the distances of its group, which of its trees have a mesh. So the same rule is worked out here
//! ([`Rule`], read in that program), as the engine asks for the work, and what comes out is followed from frame to frame. Nothing is written into
//! the engine's memory, and nothing waits: what cannot be had at once is left out.
//!
//! A tree is in several groups at a time: one has its mesh and another its flat picture, and each knows only of its own. What is drawn of a tree in a
//! frame is what all of them together say, so a tree is followed by where it stands.
//!
//! Not seen from here: the far model of a whole group, trees that are no group's, and whether a hill stands before a tree.
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, DefaultHasher, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, TryLockError};

use tequila_journal::changes::{Change, Thing};
use tequila_journal::{note, wants};

use crate::render::engine::Pipe;
use crate::render::recorder::Recorder;
use crate::render::frames;

use super::sight::{self, Camera, LEAP, dot, less};

/// What a tree is seen in, by its number in a file.
pub(super) const VIEWS: [&str; 4] = ["the picture", "the sun's shadows", "a lamp's shadows", "other views"];
/// Only in the first ones is each tree followed. (A lamp has its own place, and there are many of them.)
const FOLLOWED: usize = 2;
/// The details: the meshes from the finest on, and what comes behind them.
pub(super) const DETAILS: [&str; 8] = ["mesh 1", "mesh 2", "mesh 3", "mesh 4", "flat picture", "nothing", "not there", "not the group's"];
const FLAT: u8 = 4;
const NOTHING: u8 = 5;
/// Its group was not given to the card before.
const NOT_THERE: u8 = 6;
/// So near that its group leaves it out. (The game must draw it by itself then: a guess.)
const NEAR: u8 = 7;

/// The numbers of `CS_Tree_BatchCull`, `_ImposterOnly`, `_ValidateInst`, `_ValidateInstInv` and `CS_Tree_BatchCullReflect`. (Worked out from the
/// game's file: the first two came out as they are known.)
const CHOOSES: [u64; 5] = [0x5567_9a05_4764_9d0b, 0x89d0_8e56_1897_d4e5, 0x7c9a_6a83_826c_dfac, 0x21f7_ad78_6362_0328, 0x6b63_8f32_efd6_f858];

/// What makes no sense: more groups for one piece of work, or trees in a group.
const GROUPS: usize = 1 << 13;
const TREES: u32 = 1 << 16;
/// A group that was not seen for so many frames is forgotten, looked for as often.
const FORGOTTEN: u64 = 900;
/// A view that was not drawn for so many frames begins anew: something was loaded.
const PAUSE: u64 = 30;
/// So many frames from its beginning on nothing has come just now: the world is still being read in. (A guess.)
const BEGINNING: u64 = 60;

// ---- The rule -----------------------------------------------------------------------------------------------------------------------------

/// How the card chooses, for one tree of a group. Distances in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Rule {
    /// Where each mesh ends (below 0: the group has none such), and over how much before that it fades.
    ends: [f32; 4],
    fades: [f32; 4],
    /// Meshes do not fade, but change in the middle of it.
    hard: bool,
    /// Where the flat picture has taken over, in front of what the group begins with; over how much it does; where it ends. (0: there is none.)
    flat: f32,
    over: f32,
    far: f32,
    begins: f32,
    /// Where the whole tree begins to fade, and is gone.
    out: [f32; 2],
    /// How much farther larger trees keep their mesh.
    larger: f32,
    /// Where there is no flat picture: up to where a tree with a mesh is not the group's, times what the tree itself says, and over how much it comes.
    near: [f32; 2],
    /// What the group has to draw at all: a bit for each mesh, and one for the flat picture ([`FLAT`]).
    has: u8,
    /// Which mesh each of [`Rule::ends`] is. The engine gives a group only the meshes it needs just now, and counts them from the first of those.
    which: [u8; 4],
    /// All that is known of where the model's meshes end and over how much they fade, by the mesh itself (below 0: nothing is).
    all: [[f32; 4]; 2],
}

/// Which mesh each of a group's is, by where its parts begin among all of the model's. `first`: where the group's first mesh begins; `next`: where the
/// ones after it do, from there on, and behind the last one how many parts there are. (A model with fewer than four has its last ones, but always the
/// finest.)
fn meshes(first: u32, next: [u32; 4]) -> [u8; 4] {
    let end = next[3];
    [0, 1, 2, 3].map(|i| {
        let begins = first + if i == 0 { 0 } else { next[i - 1] };
        let over = next[i..].iter().filter(|&&n| n == end).count() + i;
        if begins == 0 { 0 } else { over.saturating_sub(1).min(3) as u8 }
    })
}

/// What the card knows of one tree.
#[derive(Clone, Copy, Debug)]
struct Own {
    /// How large it is.
    scale: f32,
    /// What it says for [`Rule::near`].
    near: f32,
}

/// What is drawn of a tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stands {
    detail: u8,
    fading: bool,
}

impl Rule {
    /// The last mesh there is.
    fn last(&self) -> usize {
        (1..4).rev().find(|&i| self.ends[i] >= 0.0).unwrap_or(0)
    }

    /// The mesh at a distance, and how much of it is left where it fades into the next.
    fn mesh(&self, away: f32) -> (usize, Option<f32>) {
        let last = self.last();
        if self.ends[1] < 0.0 {
            return (last, None);
        }
        let Some(i) = (0..last).find(|&i| self.ends[i] >= 0.0 && self.ends[i] > away) else { return (last, None) };
        let left = (self.ends[i] - away) / self.fades[i];
        match left {
            left if left.is_nan() || left >= 1.0 => (i, None),
            left if self.hard => (i + usize::from(left < 0.5), None),
            left if left < 1.0 / 255.0 => (i + 1, None),
            left if left > 0.996 => (i, None),
            left => (i, Some(left)),
        }
    }

    /// Where the flat picture begins to show, `scale`: how large the tree is.
    fn flat_from(&self, scale: f32) -> f32 {
        self.begins + (self.larger * scale).max(1.0) * (self.flat - self.over)
    }

    /// How far off a tree is for the end of its group.
    fn out_at(&self, scale: f32) -> [f32; 2] {
        let farther = if self.flat > 0.0 { scale.max(1.0) } else { 1.0 };
        [self.out[0].min(self.out[1]) * farther, self.out[1] * farther]
    }

    /// Where a tree becomes its group's, and is so wholly.
    fn near_at(&self, own: f32) -> [f32; 2] {
        let from = own * self.near[0];
        [from, from + self.near[1].max(1e-7)]
    }

    /// `marked`: the group says of each tree whether it has a mesh, and of this one that.
    fn stands(&self, away: f32, Own { scale, near }: Own, marked: Option<bool>) -> Stands {
        let has_mesh = marked != Some(false);
        let [from, to] = self.out_at(scale);
        let [near_from, near_to] = self.near_at(near);
        let near = self.flat <= 0.0 && marked == Some(true) && away <= near_to;
        let left = if near { part(away - near_from, near_to - near_from) } else { part(to - away, to - from) };
        if left <= 1.0 / 32.0 {
            return Stands { detail: if near { NEAR } else { NOTHING }, fading: false };
        }
        let flat = if self.flat <= 0.0 {
            0.0
        } else if has_mesh {
            part(away - self.flat_from(scale), self.over) * part(self.far - (away - self.begins).max(0.0), self.over)
        } else {
            part(self.far - away, self.over)
        };
        let (mesh, faded) = self.mesh(away);
        let detail = if flat >= 0.5 { FLAT } else { self.which[(mesh + usize::from(faded.is_some_and(|left| left < 0.5))).min(3)] };
        // (Something of the group's own is there to be seen, and only that can fade.)
        let shows = (flat > 0.0 && self.has >> FLAT & 1 != 0) || (flat < 1.0 && self.has & 0xf != 0);
        let fading = shows && (left < 1.0 || (flat > 0.0 && flat < 1.0) || (flat < 1.0 && faded.is_some()));
        Stands { detail: if self.has >> detail & 1 != 0 { detail } else { NOTHING }, fading }
    }

    /// Where a change is over by the rule. (Not a number: it has no such border.)
    fn border(&self, from: u8, to: u8, Own { scale, near }: Own) -> f32 {
        let out = self.out_at(scale);
        match (from, to) {
            (NEAR, _) => self.near_at(near)[1],
            (_, NEAR) => self.near_at(near)[0],
            (FLAT, NOTHING) => out[1].min(self.begins + self.far),
            (NOTHING | NOT_THERE, FLAT) => out[0].min(self.begins + self.far - self.over),
            (_, NOTHING) => out[1],
            (NOTHING | NOT_THERE, _) => out[0],
            (_, FLAT) => self.flat_from(scale) + self.over,
            (FLAT, _) => self.flat_from(scale),
            (from, to) => {
                // (The end of a mesh there is: outward the last one passed, inward the first.)
                let [ends, fades] = self.all;
                let there = |i: &usize| ends[*i] >= 0.0;
                let outward = to > from;
                let i = if outward { (usize::from(from)..usize::from(to).min(4)).rev().find(there) } else { (usize::from(to).min(4)..4).find(there) };
                let within = if self.hard { 0.5 } else if outward { 0.0 } else { 1.0 };
                i.map_or(f32::NAN, |i| ends[i] - within * fades[i].max(0.0))
            }
        }
    }
}

/// `n` of `of`, between nothing and all.
fn part(n: f32, of: f32) -> f32 {
    if of > 0.0 { (n / of).clamp(0.0, 1.0) } else { f32::from(u8::from(n > 0.0)) }
}

// ---- What is given to the card -------------------------------------------------------------------------------------------------------------

/// A tree, put together from its groups.
struct Tree {
    at: [f32; 3],
    thing: Thing,
    /// The last frame that [`Tree::thing`] knows of, and the one that is being put together now with what is drawn of it there.
    last: u64,
    turn: u64,
    now: Stands,
    away: f32,
    /// How large it is, from its middle on, and what it is.
    radius: f32,
    own: Own,
    model: u32,
    /// The groups that have its mesh and its flat picture.
    by: [u32; 2],
    /// What its groups have to draw, in that frame and in the one before.
    has: u8,
    had: u8,
}

/// A group as it was when the card had it last.
struct Group {
    key: u64,
    seen: u64,
    rule: Rule,
    trees: Vec<(u32, Own)>,
}

#[derive(Default)]
struct View {
    groups: Vec<Group>,
    trees: Vec<Tree>,
    /// Where each group is in there, and each tree by its place in the world.
    by_key: HashMap<u64, u32, BuildHasherDefault<DefaultHasher>>,
    by_place: HashMap<[u32; 3], u32, BuildHasherDefault<DefaultHasher>>,
    /// Of each model how many parts it has (its number can become another one's), and [`Rule::all`].
    models: HashMap<u32, (u32, [[f32; 4]; 2]), BuildHasherDefault<DefaultHasher>>,
    /// How many frames it was in (one with a menu before all may have none of it). A new one is where the engine has the view's data elsewhere: two of
    /// the engine's frames can be recorded while the window shows one.
    turn: u64,
    data: u32,
    frame: u64,
    swept: u64,
    /// The last of them in which somebody could not look.
    bad: [u64; 4],
    /// How often it was told what is in it (for the log).
    told: u32,
}

static STATE: [Mutex<Option<View>>; VIEWS.len()] = [const { Mutex::new(None) }; VIEWS.len()];
/// A group of that view could not be looked at because another thread was at it.
static PASSED_OVER: [AtomicBool; VIEWS.len()] = [const { AtomicBool::new(false) }; VIEWS.len()];

/// What a view has had since the start.
struct Counts {
    looks: AtomicU64,
    groups: AtomicU64,
    trees: AtomicU64,
    in_sight: AtomicU64,
    out_of_sight: AtomicU64,
    unread: AtomicU64,
    flags: AtomicU64,
}

static COUNTS: [Counts; VIEWS.len()] = [const { Counts::none() }; VIEWS.len()];

impl Counts {
    const fn none() -> Counts {
        let [looks, groups, trees, in_sight, out_of_sight, unread, flags] = [const { AtomicU64::new(0) }; 7];
        Counts { looks, groups, trees, in_sight, out_of_sight, unread, flags }
    }
}

pub(super) fn sample() {
    if !wants::<tequila_journal::kinds::Trees>() {
        return;
    }
    for (view, c) in COUNTS.iter().enumerate() {
        let of = |n: &AtomicU64| n.load(Relaxed);
        if of(&c.looks) + of(&c.unread) > 0 {
            note!(Trees {
                view: view as u64,
                looks: of(&c.looks),
                groups: of(&c.groups),
                trees: of(&c.trees),
                in_sight: of(&c.in_sight),
                out_of_sight: of(&c.out_of_sight),
                unread: of(&c.unread),
                flags: of(&c.flags),
            });
        }
    }
}

/// Whether that program chooses the detail of trees.
#[inline]
pub(super) fn chooses(program: u64) -> bool {
    CHOOSES.contains(&program)
}

/// Reads what the processor wrote for the card: words from an address on. None: they are not there.
///
/// # Safety
/// The recorder is at a dispatch of the engine's, and the address is of something that belongs to it.
unsafe fn words<const N: usize>(rec: &Recorder, address: u64) -> Option<[u32; N]> {
    let mut to = [0u32; N];
    // SAFETY: room for all of them; the engine writes nothing there while the card is to read it.
    unsafe { rec.read_own(address, to.as_mut_ptr().cast(), 4 * N as u64) }.then_some(to)
}

/// The same as numbers with a fraction, all of them sound.
unsafe fn numbers<const N: usize>(rec: &Recorder, address: u64) -> Option<[f32; N]> {
    // SAFETY: the caller's.
    let to = unsafe { words::<N>(rec, address) }?.map(f32::from_bits);
    to.iter().all(|n| n.is_finite()).then_some(to)
}

fn hashed(all: impl IntoIterator<Item = u32>) -> u64 {
    let mut hasher = DefaultHasher::new();
    all.into_iter().for_each(|n| hasher.write_u32(n));
    hasher.finish()
}

/// The buffers the program reads.
#[derive(Clone, Copy)]
struct Bound {
    /// For each piece of work the group it is for, and how many there are.
    list: (u64, u32),
    /// The frame's data. All places in it are counted from here.
    data: u64,
    /// What is placed in the world, and what is known of each model.
    placed: u64,
    models: u64,
}

/// The engine has the card choose the detail of trees, with `pieces` pieces of work, or as many as are written `given_at` an address.
///
/// # Safety
/// `rec` is at a dispatch of one of [`CHOOSES`], as its context says now, on the thread that records it.
pub(super) unsafe fn given(rec: &mut Recorder, pipe: Pipe, pieces: u32, given_at: Option<u64>) {
    // SAFETY: the caller's; which entries they are was read in the program.
    let bound = unsafe {
        let mut at = |slot, entry| rec.bytes_at(pipe, slot, entry);
        (|| {
            let (list, data, placed, models) = (at(1, 0)?, at(0, 86)?, at(0, 89)?, at(0, 25)?);
            Some(Bound { list: (list.0, (list.1 / 4).min(GROUPS as u64 * 8) as u32), data: data.0, placed: placed.0, models: models.0 })
        })()
    };
    let Some(mut bound) = bound else { return unread("a buffer that is not bound as expected") };
    let pieces = match given_at {
        // SAFETY: the caller's. (If the card itself writes it, that is an older one or nonsense: each group is looked at with care.)
        Some(at) => unsafe { words::<1>(rec, at) }.map(|n| n[0]).filter(|&n| n as usize <= GROUPS),
        None => Some(pieces),
    };
    let Some(pieces) = pieces else { return unread("how many groups there are") };
    bound.list.1 = bound.list.1.min(pieces);
    let Some(cameras) = sight::cameras() else { return };
    let mut before = u32::MAX;
    for i in 0..bound.list.1 {
        // SAFETY: the caller's.
        let Some([group]) = (unsafe { words::<1>(rec, bound.list.0 + 4 * u64::from(i)) }) else { break };
        // (A group of many trees has several pieces of work, one behind the other.)
        if std::mem::replace(&mut before, group) == group {
            continue;
        }
        // SAFETY: the caller's.
        if let Err(what) = unsafe { look(rec, &bound, group, &cameras) } {
            unread(what);
        }
    }
}

/// Something could not be read. The first times it is in the log what.
fn unread(what: &'static str) {
    // (Whatever it was, nothing is missing from the game for that.)
    PASSED_OVER[..FOLLOWED].iter().for_each(|view| view.store(true, Relaxed));
    if COUNTS[0].unread.fetch_add(1, Relaxed) < 12 {
        tracing::info!("journal: trees: {what} could not be read");
    }
}

/// Which view it is, by its flags. Bit 2 is a lamp's [read in the program]. Bit 6 is the picture's and bit 0 the sun's shadows' [measured: the groups of the
/// one all lie before the camera, those of the other all around it]. Both go by where the camera is, `off` metres from there at most as far as it goes in
/// a frame.
fn view_of(flags: u32, off: f32) -> usize {
    match flags {
        lamp if lamp & 4 != 0 => 2,
        _ if off >= LEAP => 3,
        picture if picture & 0x40 != 0 => 0,
        sun if sun & 1 != 0 => 1,
        _ => 3,
    }
}

/// Looks at one group. An error: what of it is not there or makes no sense.
///
/// # Safety
/// As [`given`].
unsafe fn look(rec: &Recorder, bound: &Bound, group: u32, cameras: &[Camera]) -> Result<(), &'static str> {
    // SAFETY: the caller's.
    let (of, eye, more, how) = unsafe {
        let of = words::<23>(rec, bound.data + u64::from(group)).ok_or("a group")?;
        let view = bound.data + u64::from(of[0]);
        let view = words::<4>(rec, view + 0x108).zip(words::<2>(rec, view + 0x368)).ok_or("a view")?;
        (of, view.0, view.1, words::<35>(rec, bound.data + u64::from(of[2])).ok_or("a group's distances")?)
    };
    let (count, placed) = (of[16], of[14]);
    if count == 0 {
        return Ok(());
    }
    let flags = eye[3];
    let eye = [0, 1, 2].map(|i| f32::from_bits(eye[i]));
    if count > TREES || !eye.iter().all(|n| n.is_finite()) {
        return Err("a group that makes sense");
    }
    // SAFETY: the caller's.
    let (model, [flat, far]) = unsafe {
        let model = words::<1>(rec, bound.placed + 48 * u64::from(placed) + 36).ok_or("what a group is of")?[0] & 0xffff;
        (model, numbers::<2>(rec, bound.models + 76 * u64::from(model) + 52).ok_or("a model's flat picture")?)
    };
    let parts = [26, 27, 28, 29, 30].map(|i| how[i]);
    let which = meshes(parts[0], [parts[1], parts[2], parts[3], parts[4]]);
    let how: [f32; 35] = how.map(f32::from_bits);
    let four = |at: usize| [how[at], how[at + 1], how[at + 2], how[at + 3]];
    let mut rule = Rule {
        ends: four(18),
        fades: four(12),
        hard: how[17].to_bits() & 1 != 0,
        flat: if flags & 16 != 0 { 0.0 } else { flat * f32::from_bits(more[0]) },
        // (Another length for some views.)
        over: if flags & 2 != 0 { how[16] } else { how[15] },
        far,
        begins: how[0],
        out: if flags & 8 != 0 { [f32::MAX; 2] } else { [how[22], how[23]] },
        larger: f32::from_bits(more[1]),
        near: [how[25], how[24]],
        has: (0..4).fold(u8::from(of[7] != u32::MAX) << FLAT, |has, i| has | u8::from(of[3 + i] != u32::MAX) << which[i]),
        which,
        all: [[-1.0; 4]; 2],
    };
    if [rule.ends, rule.fades].iter().flatten().chain([&rule.flat, &rule.over, &rule.begins, &rule.out[0], &rule.larger]).any(|n| !n.is_finite()) {
        return Err("distances that make sense");
    }
    let trees = match of[10] {
        0 if of[11] == u32::MAX => return Err("where a group's trees are"),
        0 => bound.data + u64::from(of[11]),
        // SAFETY: the caller's: the card is about to read that view.
        place => unsafe { rec.view_bytes(place) }.filter(|(_, bytes)| *bytes >= 64 * u64::from(count)).ok_or("a buffer of trees")?.0,
    };
    let newest = cameras.first().ok_or("the camera")?;
    let off = less(eye, newest.at);
    let view = view_of(flags, dot(off, off).sqrt());
    let mut state = match STATE[view].try_lock() {
        Ok(state) => state,
        Err(TryLockError::Poisoned(state)) => state.into_inner(),
        Err(TryLockError::WouldBlock) => {
            PASSED_OVER[view].store(true, Relaxed);
            return Ok(());
        }
    };
    let state = state.get_or_insert_default();
    let c = &COUNTS[view];
    let frame = frames::now();
    if state.turn > 0 && frame > state.frame + PAUSE {
        *state = View { told: state.told, ..View::default() };
    }
    if state.turn == 0 || state.data != of[0] || frame > state.frame + 1 {
        state.turn += 1;
        c.looks.fetch_add(1, Relaxed);
    }
    (state.data, state.frame) = (of[0], frame);
    let now = state.turn;
    if PASSED_OVER[view].swap(false, Relaxed) && state.bad[0] != now {
        // (It may have been in the one before.)
        state.bad = [now, now - 1, state.bad[0], state.bad[1]];
    }
    c.groups.fetch_add(1, Relaxed);
    c.trees.fetch_add(count.into(), Relaxed);
    c.flags.fetch_or(flags.into(), Relaxed);
    if state.told < 6 {
        state.told += 1;
        tracing::info!("journal: trees in {}: {count} of model {model}, flags {flags:#x}, {rule:?}", VIEWS[view]);
    }
    if view >= FOLLOWED {
        return Ok(());
    }
    let total = parts[0].wrapping_add(parts[4]);
    let known = state.models.entry(model).or_insert((total, rule.all));
    if known.0 != total {
        *known = (total, rule.all);
    }
    for i in (0..4).filter(|&i| rule.ends[i] >= 0.0) {
        (known.1[0][usize::from(which[i])], known.1[1][usize::from(which[i])]) = (rule.ends[i], rule.fades[i]);
    }
    rule.all = known.1;
    // SAFETY: the caller's.
    let first = unsafe { words::<16>(rec, trees) }.ok_or("a tree")?;
    let key = hashed([first[3], first[7], first[11], count, placed]);
    let which = match state.by_key.get(&key) {
        Some(&which) => which as usize,
        None => {
            // SAFETY: the caller's.
            let read = (0..count).map(|i| unsafe { words::<16>(rec, trees + 64 * u64::from(i)) }).collect::<Option<Vec<_>>>().ok_or("a tree")?;
            let mut own_trees = Vec::with_capacity(read.len());
            for tree in &read {
                let place = [tree[3], tree[7], tree[11]];
                let at = place.map(f32::from_bits);
                let scale = 1.0 / f32::from_bits(tree[12]).min(f32::from_bits(tree[14]));
                if !at.iter().all(|n| n.is_finite()) {
                    return Err("where a tree is");
                }
                let own_near = half(tree[15] as u16);
                let own = Own { scale: if scale.is_finite() && scale > 0.0 { scale } else { 1.0 }, near: if own_near.is_finite() { own_near } else { 0.0 } };
                let all = &mut state.trees;
                let i = *state.by_place.entry(place).or_insert_with(|| {
                    // (What is there as the world begins has not come just now.)
                    all.push(Tree::new(at, own, model, now, if now > BEGINNING { NOT_THERE } else { u8::MAX }));
                    all.len() as u32 - 1
                });
                own_trees.push((i, own));
            }
            state.groups.push(Group { key, seen: 0, rule, trees: own_trees });
            state.by_key.insert(key, state.groups.len() as u32 - 1);
            state.groups.len() - 1
        }
    };
    if state.groups[which].seen == now {
        return Ok(());
    }
    (state.groups[which].seen, state.groups[which].rule) = (now, rule);
    let marks = of[13];
    let mut bits = (u32::MAX, 0);
    let all = std::mem::take(&mut state.groups[which].trees);
    for (i, &(tree, own)) in all.iter().enumerate() {
        let i = i as u32;
        if marks != u32::MAX && bits.0 != i / 32 {
            // SAFETY: the caller's. (What cannot be read is as if nothing were said of it.)
            bits = (i / 32, unsafe { words::<1>(rec, bound.data + u64::from(marks) + 4 * u64::from(i / 32)) }.map_or(u32::MAX, |w| w[0]));
        }
        let tree = &mut state.trees[tree as usize];
        if tree.turn != now {
            if let Some((change, missed, new_rule)) = tree.over(&state.bad) {
                tell(view, c, &state.groups, cameras, tree, change, missed, new_rule);
            }
            tree.begins(now);
        }
        let way = less(eye, tree.at);
        let away = dot(way, way).sqrt();
        let stands = rule.stands(away, own, (marks != u32::MAX).then_some(bits.1 >> (i % 32) & 1 != 0));
        tree.adds(stands, &rule, which as u32, away, own, how[5] * own.scale, model);
    }
    state.groups[which].trees = all;
    if now > state.swept + FORGOTTEN {
        state.swept = now;
        state.sweep(now);
    }
    Ok(())
}

impl Tree {
    fn new(at: [f32; 3], own: Own, model: u32, now: u64, was: u8) -> Tree {
        let nothing = Stands { detail: NOTHING, fading: false };
        Tree { at, thing: Thing::new(was), last: now - 1, turn: 0, now: nothing, away: 0.0, radius: 0.0, own, model, by: [u32::MAX; 2], has: 0, had: 0 }
    }

    fn begins(&mut self, turn: u64) {
        (self.turn, self.now, self.had, self.has) = (turn, Stands { detail: NOTHING, fading: false }, self.has, 0);
    }

    /// One of its groups says what it draws of it.
    #[allow(clippy::too_many_arguments)]
    fn adds(&mut self, stands: Stands, rule: &Rule, group: u32, away: f32, own: Own, radius: f32, model: u32) {
        let shown = |detail: u8| detail <= FLAT;
        self.away = away;
        self.has |= rule.has;
        self.now.fading |= stands.fading;
        if rule.has & 0xf != 0 {
            self.by[0] = group;
        }
        if rule.has >> FLAT & 1 != 0 {
            self.by[1] = group;
        }
        let better = if shown(self.now.detail) { stands.detail < self.now.detail } else { shown(stands.detail) || stands.detail == NEAR };
        if better {
            (self.now.detail, self.own, self.radius, self.model) = (stands.detail, own, radius, model);
        }
    }

    /// All groups of its frame were there: what has changed since the last one, how many it was missing in between, and whether its groups have something
    /// else to draw now. `bad`: the frames in which somebody could not look.
    fn over(&mut self, bad: &[u64]) -> Option<(Change, u64, bool)> {
        if self.turn == 0 {
            return None;
        }
        let (last, Stands { detail, fading }) = (std::mem::replace(&mut self.last, self.turn), self.now);
        if bad.contains(&self.turn) {
            return None;
        }
        let was = self.thing.was();
        if was == u8::MAX {
            self.thing = Thing::new(detail);
            return None;
        }
        // (A frame in which nobody could look is none that it was missing in.)
        let missed = if bad.iter().any(|&bad| bad > last) { 0 } else { self.turn - last - 1 };
        // What was not there, or not in the frames before, is a change also where it stands in the same detail.
        if was == NOT_THERE || missed > 0 {
            self.thing = Thing::new(detail);
            return (detail != NOTHING).then_some((Change { from: was, to: detail, faded: 0 }, if was == NOT_THERE { 0 } else { missed }, false));
        }
        self.thing.is(detail, fading).map(|change| (change, 0, self.has != self.had))
    }
}

/// A tree is drawn in another detail: it is written down if that can be seen.
#[allow(clippy::too_many_arguments)]
fn tell(view: usize, c: &Counts, groups: &[Group], cameras: &[Camera], tree: &Tree, change: Change, missed: u64, new_rule: bool) {
    let Some(newest) = cameras.first() else { return };
    let size = newest.size(tree.radius, tree.away);
    // It is one that can be seen if the tree was in the picture before it too, all the while it was missing.
    if size < sight::SMALL || !sight::saw(cameras, tree.at, missed.max(1) as usize) {
        c.out_of_sight.fetch_add(1, Relaxed);
        return;
    }
    c.in_sight.fetch_add(1, Relaxed);
    // The rule is that of the group with the flat picture where that takes part, else of the one with the mesh.
    let by = if [change.from, change.to].contains(&FLAT) { [tree.by[1], tree.by[0]] } else { tree.by };
    let rule = by.iter().find_map(|&by| groups.get(by as usize)).map(|group| &group.rule);
    note!(TreeChange {
        // (The same tree has one number in all views. A number with a fraction holds 48 bits of it.)
        tree: hashed(tree.at.map(f32::to_bits)) >> 16,
        view: view as u64,
        from: change.from.into(),
        to: change.to.into(),
        distance: tree.away.into(),
        border: rule.map_or(f32::NAN, |rule| rule.border(change.from, change.to, tree.own)).into(),
        faded: change.faded.into(),
        missed: missed,
        new_rule: u64::from(new_rule),
        size: size.into(),
        speed: newest.speed.into(),
        model: tree.model.into(),
    });
}

/// Tells of every tree that is in the picture now, whether it changes or not. (Once for a mark, so the way through the table is no matter.)
pub(super) fn near() {
    if !wants::<tequila_journal::kinds::NearTree>() {
        return;
    }
    let Some(cameras) = sight::cameras() else { return };
    // (Whoever is at it is through at once. Without the sun's nothing is said of the shadow.)
    let [picture, sun] = [&STATE[0], &STATE[1]].map(|state| state.lock().unwrap_or_else(|e| e.into_inner()));
    let Some(picture) = &*picture else { return };
    let drawn = |view: &View, tree: &Tree| tree.turn + 1 >= view.turn && tree.now.detail <= FLAT;
    for tree in picture.trees.iter().filter(|tree| drawn(picture, tree)) {
        let size = cameras[0].size(tree.radius, tree.away.max(0.1));
        if size < sight::SMALL || !sight::saw(&cameras, tree.at, 0) {
            continue;
        }
        let place = tree.at.map(f32::to_bits);
        let there = sun.as_ref().and_then(|sun| Some((sun, sun.trees.get(*sun.by_place.get(&place)? as usize)?)));
        let in_sun = there.filter(|(sun, tree)| drawn(sun, tree)).map(|(_, tree)| u64::from(tree.now.detail));
        note!(NearTree {
            tree: hashed(place) >> 16,
            detail: tree.now.detail.into(),
            in_sun: tequila_journal::known(in_sun),
            distance: tree.away.into(),
            size: size.into(),
            x: tree.at[0].into(),
            y: tree.at[1].into(),
            z: tree.at[2].into(),
            model: tree.model.into(),
        });
    }
}

impl View {
    /// Forgets the groups that were not there for long, and the trees that are in no group any more.
    fn sweep(&mut self, now: u64) {
        let mut groups = vec![u32::MAX; self.groups.len()];
        let mut trees = vec![u32::MAX; self.trees.len()];
        for (i, group) in std::mem::take(&mut self.groups).into_iter().enumerate().filter(|(_, group)| group.seen + FORGOTTEN > now) {
            groups[i] = self.groups.len() as u32;
            self.groups.push(group);
        }
        let mut kept = 0;
        for (tree, _) in self.groups.iter_mut().flat_map(|group| &mut group.trees) {
            let new = &mut trees[*tree as usize];
            if *new == u32::MAX {
                *new = kept;
                kept += 1;
            }
            *tree = *new;
        }
        let mut all: Vec<Option<Tree>> = (0..kept).map(|_| None).collect();
        for (i, mut tree) in std::mem::take(&mut self.trees).into_iter().enumerate().filter(|(i, _)| trees[*i] != u32::MAX) {
            tree.by = tree.by.map(|by| groups.get(by as usize).copied().unwrap_or(u32::MAX));
            all[trees[i] as usize] = Some(tree);
        }
        self.trees = all.into_iter().flatten().collect();
        self.by_key = self.groups.iter().enumerate().map(|(i, group)| (group.key, i as u32)).collect();
        self.by_place = self.trees.iter().enumerate().map(|(i, tree)| (tree.at.map(f32::to_bits), i as u32)).collect();
    }
}

/// A number of sixteen bits.
fn half(bits: u16) -> f32 {
    let (sign, exponent, rest) = (if bits >> 15 == 0 { 1.0 } else { -1.0 }, i32::from(bits >> 10 & 31), f32::from(bits & 1023));
    sign * match exponent {
        0 => rest * (-24f32).exp2(),
        31 if rest == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1024.0 + rest) * ((exponent - 25) as f32).exp2(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Meshes to 30, 60 and 90 m, with fades of 5 m, the flat picture from 110 to 120 m, and nothing behind 400.
    const RULE: Rule = Rule {
        ends: [30.0, 60.0, 90.0, 500.0],
        fades: [5.0; 4],
        hard: false,
        flat: 120.0,
        over: 10.0,
        far: 1000.0,
        begins: 0.0,
        out: [380.0, 400.0],
        larger: 1.0,
        near: [0.0, 0.0],
        has: 0x1f,
        which: [0, 1, 2, 3],
        all: [[30.0, 60.0, 90.0, 500.0], [5.0; 4]],
    };
    const ONE: Own = Own { scale: 1.0, near: 1.0 };
    const TWICE: Own = Own { scale: 2.0, near: 1.0 };

    fn at(rule: Rule, away: f32) -> (u8, bool) {
        let s = rule.stands(away, ONE, None);
        (s.detail, s.fading)
    }

    #[test]
    fn a_tree_goes_through_its_details_with_the_distance() {
        let all = [10.0, 26.0, 29.0, 31.0, 59.0, 70.0, 100.0, 112.0, 118.0, 121.0, 390.0, 401.0].map(|away| at(RULE, away));
        let told = [(0, false), (0, true), (1, true), (1, false), (2, true), (2, false), (3, false), (3, true), (4, true), (4, false), (4, true), (5, false)];
        assert_eq!(all, told);
    }

    #[test]
    fn without_a_fade_a_mesh_changes_in_its_middle() {
        let hard = Rule { hard: true, ..RULE };
        assert_eq!([27.0, 28.0].map(|away| at(hard, away)), [(0, false), (1, false)]);
        assert_eq!([hard.border(0, 1, ONE), hard.border(1, 0, ONE)], [27.5; 2]);
    }

    #[test]
    fn a_mesh_that_is_not_there_is_left_out() {
        // Only the coarsest and the finest: what lies between is the next that is there.
        let two = Rule { ends: [30.0, 60.0, -1.0, -1.0], ..RULE };
        assert_eq!([10.0, 50.0, 90.0].map(|away| at(two, away).0), [0, 1, 1]);
        let one = Rule { ends: [30.0, -1.0, -1.0, -1.0], ..RULE };
        assert_eq!([10.0, 50.0].map(|away| at(one, away)), [(0, false); 2]);
        assert_eq!(RULE.stands(10.0, ONE, Some(false)), Stands { detail: FLAT, fading: false }, "the game has none for this tree");
        assert_eq!(at(Rule { flat: 0.0, ..RULE }, 200.0), (3, false), "no flat picture");
        let gap = Rule { ends: [30.0, 60.0, -1.0, 500.0], all: [[30.0, 60.0, -1.0, 500.0], [5.0; 4]], ..RULE };
        assert_eq!([gap.border(1, 3, ONE), gap.border(3, 2, ONE)], [60.0, 495.0]);
    }

    #[test]
    fn a_groups_first_mesh_is_not_always_the_finest() {
        // As they were in the game: a model of four meshes whose parts begin at 0, 5, 7 and 9 of 11, one that begins with its second, and the last alone.
        assert_eq!([meshes(0, [5, 7, 9, 11]), meshes(4, [7, 10, 13, 13]), meshes(9, [2; 4])], [[0, 1, 2, 3], [1, 2, 3, 3], [3; 4]]);
        // One with two meshes has the same names for them whether the group has both or only the last.
        assert_eq!([meshes(0, [5, 8, 8, 8])[..2].to_vec(), meshes(5, [3; 4])[..1].to_vec()], [vec![0, 3], vec![3]]);
        let last = Rule { ends: [9999.0, -1.0, -1.0, -1.0], which: [3; 4], has: 0b1000, flat: 0.0, ..RULE };
        assert_eq!(at(last, 50.0), (3, false));
        assert_eq!([last.border(2, 3, ONE), last.border(3, 1, ONE)], [90.0, 55.0], "from what is known of the model");
    }

    #[test]
    fn larger_trees_keep_their_mesh_for_longer() {
        assert_eq!([ONE, TWICE].map(|own| RULE.stands(150.0, own, None).detail), [FLAT, 3]);
        assert_eq!(RULE.border(3, FLAT, TWICE), 230.0);
    }

    #[test]
    fn each_change_is_over_at_its_border() {
        let border = |from, to| RULE.border(from, to, ONE);
        assert_eq!([border(0, 1), border(1, 0), border(1, 2), border(0, 2)], [30.0, 25.0, 60.0, 60.0]);
        assert_eq!([border(3, FLAT), border(FLAT, 3), border(FLAT, NOTHING), border(NOTHING, FLAT), border(NOT_THERE, FLAT)], [120.0, 110.0, 400.0, 380.0, 380.0]);
        // At the border itself nothing fades any more, and just before it does.
        for (from, to) in [(0u8, 1u8), (1, 2), (2, 3), (3, FLAT)] {
            let (out, back) = (border(from, to), border(to, from));
            assert_eq!([at(RULE, out + 0.1), at(RULE, back - 0.1)], [(to, false), (from, false)]);
            assert!(at(RULE, out - 0.1).1 && at(RULE, back + 0.1).1, "{from} to {to}");
        }
    }

    #[test]
    fn a_marked_tree_up_close_is_not_the_groups() {
        // (Only without a flat picture, and only what the group marks.)
        let rule = Rule { flat: 0.0, near: [10.0, 4.0], ..RULE };
        let stands = |away, marked| rule.stands(away, TWICE, marked).detail;
        assert_eq!([5.0, 9.0, 20.0].map(|away| stands(away, Some(true))), [NEAR, NEAR, 0]);
        assert_eq!([stands(5.0, None), stands(5.0, Some(false)), RULE.stands(5.0, ONE, Some(true)).detail], [0; 3]);
        assert!(rule.stands(12.0, ONE, Some(true)).fading);
        assert_eq!([rule.border(NEAR, 0, ONE), rule.border(0, NEAR, ONE)], [14.0, 10.0]);
    }

    /// What two groups say of a tree in one frame after the other, each `(how far, whether each is there)`.
    fn follow(tree: &mut Tree, from: u64, frames: &[(f32, [bool; 2])], bad: &[u64]) -> Vec<(u8, u8, u32, u64)> {
        let groups = [Rule { has: 1, ends: [30.0, -1.0, -1.0, -1.0], out: [125.0, 145.0], ..RULE }, Rule { has: 1 << FLAT, ..RULE }];
        let mut all = Vec::new();
        for (turn, (away, there)) in (from..).zip(frames) {
            if there.contains(&true) {
                all.extend(tree.over(bad).map(|(c, missed, _)| (c.from, c.to, c.faded, missed)));
                tree.begins(turn);
            }
            for (i, rule) in groups.iter().enumerate().filter(|(i, _)| there[*i]) {
                tree.adds(rule.stands(*away, ONE, None), rule, i as u32, *away, ONE, 5.0, 0);
            }
        }
        all.extend(tree.over(bad).map(|(c, missed, _)| (c.from, c.to, c.faded, missed)));
        all
    }

    #[test]
    fn a_tree_is_what_all_its_groups_draw() {
        let new = || Tree::new([0.0; 3], ONE, 0, 1, u8::MAX);
        let both = [true; 2];
        // Its mesh goes as its flat picture comes, and that its mesh's group ends behind it is nothing.
        let away = [105.0, 112.0, 118.0, 122.0, 135.0, 150.0].map(|away| (away, both));
        assert_eq!(follow(&mut new(), 1, &away, &[]), [(0, FLAT, 2, 0)]);
        // The flat picture ends long before its group does: nothing is there then, and no mesh.
        let end = Rule { far: 200.0, has: 1 << FLAT, ..RULE };
        assert_eq!([150.0, 195.0, 250.0].map(|away| at(end, away)), [(FLAT, false), (FLAT, true), (NOTHING, false)]);
        assert_eq!([end.border(FLAT, NOTHING, ONE), end.border(NOTHING, FLAT, ONE)], [200.0, 190.0]);
        // Up close with no mesh there is nothing either, until that comes.
        let late = [(50.0, [false, true]), (50.0, [false, true]), (50.0, both)];
        assert_eq!(follow(&mut new(), 1, &late, &[]), [(NOTHING, 0, 0, 0)]);
    }

    #[test]
    fn a_tree_that_was_missing_says_for_how_long() {
        let (both, none) = ([true; 2], [false; 2]);
        let gone = [(50.0, both), (50.0, none), (50.0, none), (50.0, both)];
        assert_eq!(follow(&mut Tree::new([0.0; 3], ONE, 0, 1, u8::MAX), 1, &gone, &[]), [(0, 0, 0, 2)]);
        assert_eq!(follow(&mut Tree::new([0.0; 3], ONE, 0, 1, u8::MAX), 1, &gone, &[3, 2]), [], "nobody could look then");
        assert_eq!(follow(&mut Tree::new([0.0; 3], ONE, 0, 100, NOT_THERE), 100, &[(150.0, both)], &[]), [(NOT_THERE, FLAT, 0, 0)]);
    }

    #[test]
    fn what_is_forgotten_leaves_the_others_as_they_are() {
        let tree = |x: f32, by| Tree { by, ..Tree::new([x, 0.0, 0.0], ONE, 0, 1, FLAT) };
        let group = |key, seen, trees: &[u32]| Group { key, seen, rule: RULE, trees: trees.iter().map(|&t| (t, ONE)).collect() };
        let mut view = View {
            groups: vec![group(7, 1, &[0, 1]), group(8, 2000, &[2, 1])],
            trees: vec![tree(1.0, [0, 0]), tree(2.0, [0, 1]), tree(3.0, [1, 1])],
            ..View::default()
        };
        view.sweep(2001);
        assert_eq!((view.groups.len(), view.by_key.get(&8), view.by_key.get(&7)), (1, Some(&0), None));
        assert_eq!(view.groups[0].trees.iter().map(|&(t, _)| view.trees[t as usize].at[0]).collect::<Vec<_>>(), [3.0, 2.0]);
        assert_eq!(view.trees.iter().map(|t| t.by).collect::<Vec<_>>(), [[0, 0], [u32::MAX, 0]]);
        assert_eq!(view.by_place.len(), 2);
    }

    #[test]
    fn views_and_small_numbers() {
        assert_eq!([(0x160, 0.1), (0x1a3, 0.1), (4, 0.1), (0x160, 90.0), (4, 90.0), (0x120, 0.1)].map(|(flags, off)| view_of(flags, off)), [0, 1, 2, 3, 2, 3]);
        assert_eq!([0x3c00, 0xc000, 0x3555, 0x0001].map(half), [1.0, -2.0, 0.333_251_95, 5.960_464_5e-8]);
        assert!(half(0x7c00).is_infinite() && half(0x7e00).is_nan());
    }
}
