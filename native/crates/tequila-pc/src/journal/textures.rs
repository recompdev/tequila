//! How finely each texture of the game's files is wanted, allowed and loaded, and what holds it back. (The kinds here: [`tequila_journal::kinds::Textures`],
//! `TextureChange`, `TextureQueue`.)
//!
//! The engine keeps a texture's fineness as a number of levels: one more doubles its width. Read in its program, not in anything written down:
//! - What is drawn asks by **groups** of textures, in one of four bands ([`Group::wanted`]). If memory is short, the engine lowers a group's **cap**, those
//!   that matter least first (`tex_stream_budget_lower_caps`), and the lower of the two is what counts.
//! - A **texture** counts how many groups name it in each band, and the finest is what it is allowed ([`Texture::allowed`]). So what it would be without the
//!   budget is not there: it is found here by going through the groups that are held back.
//! - A texture's **slot** has what it was queued for, and what there is.
//!
//! Wanted above allowed: too little memory for textures. Allowed above loaded: too slow. Nothing is said about whether it was in the picture.
//!
//! All of it is read once a second on the journal's own thread, with copies that a bad address only makes fail, while the engine goes on: a texture can be
//! caught between two steps. For why something waits, two functions of the engine's are listened to and nothing in them is changed.
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

use larp_game::hooks::MipCounts;
use tequila_journal::{note, wants};

use super::inside::{Inside, Part};

/// How a texture stands. In the order of the file's list `texture`.
pub(super) const STATES: [&str; 5] = ["as fine as wanted", "held back by the budget", "waiting to be asked for", "on its way", "not wanted"];
const FINE: u8 = 0;
const BUDGET: u8 = 1;
const WAITS: u8 = 2;
const ON_ITS_WAY: u8 = 3;
const NOT_WANTED: u8 = 4;

/// Not oftener than this, however often the journal looks.
const EVERY: Duration = Duration::from_millis(900);

/// Where the engine has the descriptions of its three pools: groups, textures, and the nodes of the trees in which a group has its textures. One has where
/// they lie, how large each is, how many there can be, and at +0x28 a bit for each that is taken.
const POOLS: [usize; 3] = [0x98C_C208, 0x98D_26A0, 0x98C_C210];
const SIZES: [usize; 3] = [16, 16, 48];
/// Where the textures of each file begin, by the number a [`Texture`] has for its file. (A texture's own entry has another number for it, one less, and
/// that one is for the list of files.)
const INFOS: usize = 0x98D_4B40;
/// How many slots there are.
const SLOTS: usize = 0x92A_7F4C;
const SLOT: usize = 16;
const CLASSES: usize = 4096;
const CLASS: usize = 56;
/// The most any pool may have to be believed (a group names a node in 18 bits).
const MOST: usize = 1 << 18;
/// So many nodes are read for all groups together, at the most.
const NODES: usize = 50_000;

static BASE: AtomicUsize = AtomicUsize::new(0);

fn at<const N: usize>(from: &[u8], place: usize) -> Option<[u8; N]> {
    from.get(place..place.checked_add(N)?)?.try_into().ok()
}
fn u16_at(from: &[u8], place: usize) -> Option<u16> {
    at(from, place).map(u16::from_le_bytes)
}
fn u32_at(from: &[u8], place: usize) -> Option<u32> {
    at(from, place).map(u32::from_le_bytes)
}
fn u64_at(from: &[u8], place: usize) -> Option<u64> {
    at(from, place).map(u64::from_le_bytes)
}

// ---- What the engine has written ------------------------------------------------------------------------------------------------------------

/// Textures that are asked for together. Bands: 0 to 3, 3 the finest, 4 none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Group {
    /// The first node of its tree, counted from 1; nought: it has no textures.
    root: u32,
    wanted: u8,
    cap: u8,
}

impl Group {
    fn of(bytes: &[u8]) -> Option<Group> {
        Some(Group { root: u32_at(bytes, 8)? & 0x3_FFFF, wanted: bytes.get(13)? >> 1 & 7, cap: bytes.get(14)? >> 1 & 7 })
    }

    /// It would be finer if there were memory for it.
    fn held_back(self) -> bool {
        self.wanted < 4 && self.wanted > self.cap
    }
}

/// A texture that some group names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Texture {
    file: u8,
    /// Its place among the file's textures.
    index: u16,
    /// Levels: 0 if no group wants any.
    allowed: u8,
}

impl Texture {
    fn of(bytes: &[u8]) -> Option<Texture> {
        let word = u32_at(bytes, 4)?;
        let band = (word >> 23 & 7) as u8;
        Some(Texture { file: (word >> 15) as u8, index: (word & 0x7FFF) as u16, allowed: if band == 4 { 0 } else { band + 1 } })
    }
}

/// Levels of a texture of so many, when a group asks for it in that band.
fn levels(band: u8, entries: u8) -> u8 {
    if band > 3 { 0 } else { band.min(entries.saturating_sub(1)) + 1 }
}

/// What textures of the same size and format have in common.
#[derive(Clone, Copy)]
struct Class<'a>(&'a [u8]);

impl Class<'_> {
    /// How many levels there are to load. (The last has all smaller ones in it.)
    fn entries(self) -> u8 {
        let large = u32_at(self.0, 0).is_some_and(|key| key >= 0x1000_0000);
        (u32_at(self.0, 4).unwrap_or(0) & 7) as u8 + u8::from(large)
    }

    fn size(self) -> [u16; 2] {
        [8, 10].map(|place| u16_at(self.0, place).unwrap_or(0))
    }

    /// What so many levels take, as the engine counts it for its budget (`+0x54F0DE0`).
    fn bytes(self, levels: u8) -> u64 {
        let (entries, whole) = (self.entries(), u32_at(self.0, 4).unwrap_or(0) >> 24 & 7);
        if levels == 0 || entries == 0 {
            return 0;
        }
        let levels = levels.min(entries);
        let first = 2 * usize::from(entries - levels);
        let word = |place| u64::from(u16_at(self.0, place).unwrap_or(0));
        let pages = if u32::from(levels) <= whole { word(32 + first) } else { (word(24 + first) + word(32 + first)) * word(40) };
        pages << 12
    }
}

/// What a slot says: levels it was queued for, and levels to be seen.
fn slot(bytes: &[u8]) -> Option<[u8; 2]> {
    let there = u64_at(bytes, 0)? != 0;
    let &[asked, queued, resident] = bytes.get(12..)?.first_chunk()?;
    Some([queued, if there { asked.min(resident) } else { 0 }])
}

/// The textures of a group, by their number in the pool from 1 on. `node` reads one of the tree's: which come before it, its own (four at the most), which
/// come after. False: more than `left` nodes, or one that could not be read.
fn walk(root: u32, left: &mut usize, mut node: impl FnMut(u32) -> Option<[u8; 48]>, mut each: impl FnMut(u16)) -> bool {
    let mut open = vec![root];
    while let Some(number) = open.pop() {
        if number == 0 {
            continue;
        }
        let Some(rest) = left.checked_sub(1) else { return false };
        *left = rest;
        let Some(bytes) = node(number) else { return false };
        let word = |place| u32::from(u16::from_le_bytes([bytes[place], bytes[place + 1]]));
        let high = u32::from(bytes[0x24]);
        (0..=usize::from(bytes[0x25].min(3))).for_each(|i| each(word(0x26 + 2 * i) as u16));
        open.extend([word(0x20) | (high & 3) << 16, word(0x22) | (high & 12) << 14]);
    }
    true
}

/// Levels of one texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct Levels {
    wanted: u8,
    allowed: u8,
    queued: u8,
    loaded: u8,
}

impl Levels {
    /// What is in its way now: first that it is not there yet, then that it may not be finer.
    fn state(self) -> u8 {
        match self {
            Levels { wanted: 0, .. } => NOT_WANTED,
            Levels { allowed, queued, loaded, .. } if loaded < allowed => if queued < allowed { WAITS } else { ON_ITS_WAY },
            Levels { wanted, allowed, .. } if allowed < wanted => BUDGET,
            _ => FINE,
        }
    }
}

// ---- From look to look ----------------------------------------------------------------------------------------------------------------------

/// What was last known of a texture.
struct Known {
    levels: Levels,
    state: u8,
    since: Instant,
    /// The look it was last there in.
    look: u64,
    name: u64,
    class: u16,
}

/// What the last look left for the next one.
#[derive(Default)]
pub(super) struct Before {
    last: Option<Instant>,
    looks: u64,
    known: HashMap<(u8, u16), Known>,
}

/// A texture's change that is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Told {
    name: u64,
    class: u16,
    from: u8,
    to: u8,
    levels: Levels,
    lasted: Duration,
}

impl Before {
    /// A texture as it is in this look. Told is what changed, unless it was fine and is.
    fn is(&mut self, whose: (u8, u16), name: u64, class: u16, levels: Levels, now: Instant) -> Option<Told> {
        let (state, look) = (levels.state(), self.looks);
        let new = Known { levels, state: NOT_WANTED, since: now, look, name, class };
        let known = self.known.entry(whose).or_insert(new);
        let (from, was) = (known.state, known.levels);
        // (Being asked for alone is nothing new: that is what its state says.)
        let same = from == state && Levels { queued: 0, ..was } == Levels { queued: 0, ..levels };
        let lasted = now - known.since;
        if from != state {
            known.since = now;
        }
        (known.levels, known.state, known.look, known.name, known.class) = (levels, state, look, name, class);
        let good = |state| state == FINE || state == NOT_WANTED;
        (!same && !(good(from) && good(state))).then_some(Told { name, class, from, to: state, levels, lasted })
    }

    /// The look is over: what was not in it is wanted by nobody.
    fn ends(&mut self, now: Instant) -> Vec<Told> {
        let mut gone = Vec::new();
        self.known.retain(|_, known| {
            let there = known.look == self.looks;
            if !there && ![FINE, NOT_WANTED].contains(&known.state) {
                let levels = Levels { wanted: 0, allowed: 0, ..known.levels };
                gone.push(Told { name: known.name, class: known.class, from: known.state, to: NOT_WANTED, levels, lasted: now - known.since });
            }
            there
        });
        gone
    }
}

// ---- Reading --------------------------------------------------------------------------------------------------------------------------------

/// A copy of the engine's memory; None if it is not all there.
fn copy(from: usize, length: usize) -> Option<Vec<u8>> {
    use windows_sys::Win32::System::{Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess};
    if from < 0x1_0000 {
        return None;
    }
    let (mut to, mut got) = (vec![0u8; length], 0);
    // SAFETY: a read of our own process, into room of that length; a bad address only makes it fail.
    let ok = unsafe { ReadProcessMemory(GetCurrentProcess(), from as *const _, to.as_mut_ptr().cast(), length, &mut got) };
    (ok != 0 && got == length).then_some(to)
}

fn pointer(from: usize) -> Option<usize> {
    u64_at(&copy(from, 8)?, 0).map(|n| n as usize)
}

/// One of the engine's pools: where it lies, how many there can be, and which are taken.
struct Pool {
    first: usize,
    count: usize,
    taken: Vec<u8>,
}

impl Pool {
    fn read(base: usize, which: usize) -> Option<Pool> {
        let what = copy(pointer(base + POOLS[which])?, 0x30)?;
        let (first, size, count) = (u64_at(&what, 0)? as usize, u32_at(&what, 8)? as usize, u32_at(&what, 12)? as usize);
        if size != SIZES[which] || count > MOST {
            return None;
        }
        Some(Pool { first, count, taken: copy(u64_at(&what, 0x28)? as usize, count.div_ceil(8))? })
    }

    fn taken(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.count).filter(|i| self.taken[i / 8] >> (i % 8) & 1 != 0)
    }
}

/// What a look found, all textures together.
#[derive(Debug, Default)]
struct Sums {
    /// By [`STATES`].
    states: [u64; 5],
    missing_for_budget: u64,
    missing_waiting: u64,
    groups: u64,
    held_back: u64,
    unread: u64,
}

/// Looks at every texture that is wanted. None: the tables cannot be read, or are not there yet.
fn look(base: usize, places: &MipCounts, files: usize, before: &mut Before, now: Instant, mut tell: impl FnMut(Told, Class)) -> Option<Sums> {
    let [groups, textures, nodes] = [Pool::read(base, 0)?, Pool::read(base, 1)?, Pool::read(base, 2)?];
    let mut sums = Sums::default();
    // What each texture is wanted at by the groups that are held back, as a band above nought.
    let mut above = vec![0u8; textures.count];
    let all = copy(groups.first, groups.count * SIZES[0])?;
    let mut left = NODES;
    for i in groups.taken() {
        let Some(group) = Group::of(&all[i * SIZES[0]..][..SIZES[0]]) else { continue };
        sums.groups += 1;
        if group.held_back() {
            sums.held_back += 1;
            let node = |number: u32| {
                let i = number as usize - 1;
                (i < nodes.count).then(|| copy(nodes.first + i * SIZES[2], SIZES[2]))??.try_into().ok()
            };
            let whole = walk(group.root, &mut left, node, |number| {
                if let Some(above) = usize::from(number).checked_sub(1).and_then(|i| above.get_mut(i)) {
                    *above = (*above).max(group.wanted + 1);
                }
            });
            sums.unread += u64::from(!whole);
        }
    }
    let all = copy(textures.first, textures.count * SIZES[1])?;
    let mut by_file: HashMap<u8, Vec<(usize, Texture)>> = HashMap::new();
    for i in textures.taken() {
        if let Some(texture) = Texture::of(&all[i * SIZES[1]..][..SIZES[1]]) {
            by_file.entry(texture.file).or_default().push((i, texture));
        }
    }
    let classes = copy(base + places.classes, CLASSES * CLASS)?;
    let count = u32_at(&copy(base + SLOTS, 4)?, 0)? as usize;
    let slots = copy(pointer(base + places.slots)?, count.min(1 << 16) * SLOT)?;
    before.looks += 1;
    for (file, own) in by_file {
        // (Its textures, eight bytes each: the class, the file by its other number, the slot.)
        let first = pointer(base + INFOS + 8 * usize::from(file));
        let least = own.iter().map(|(_, t)| usize::from(t.index)).min().unwrap_or(0);
        let most = own.iter().map(|(_, t)| usize::from(t.index)).max().unwrap_or(0);
        let infos = first.and_then(|first| copy(first + 8 * least, 8 * (most - least + 1)));
        // The file: it has to say itself that these are its textures. And the hash of its path.
        let number = infos.as_ref().and_then(|infos| infos.get(8 * (usize::from(own[0].1.index) - least) + 4).copied());
        let record = number.and_then(|number| copy(pointer(base + files + 8 * usize::from(number))?, 56));
        let record = record.filter(|record| u64_at(record, 0).map(|n| n as usize) == first);
        let (Some(record), Some(infos)) = (record, infos) else {
            sums.unread += own.len() as u64;
            continue;
        };
        // (Together 47 bits: they stay whole as a fraction too.)
        let path = u64::from(u32_at(&record, 36).unwrap_or(0));
        for (i, texture) in own {
            let info = 8 * (usize::from(texture.index) - least);
            let (Some(key), Some(place)) = (u32_at(&infos, info), u16_at(&infos, info + 6)) else { continue };
            let number = (key & 0xFFF) as u16;
            let class = Class(&classes[usize::from(number) * CLASS..][..CLASS]);
            // (Slot nought is nobody's.)
            let slot = usize::from(place).checked_sub(1).and_then(|_| slots.get(usize::from(place) * SLOT..)?.get(..SLOT));
            let [queued, loaded] = slot.and_then(self::slot).unwrap_or([0; 2]);
            let without = above[i].checked_sub(1).map_or(0, |band| levels(band, class.entries()));
            let levels = Levels { wanted: texture.allowed.max(without), allowed: texture.allowed, queued, loaded };
            sums.states[usize::from(levels.state())] += 1;
            sums.missing_for_budget += class.bytes(levels.wanted).saturating_sub(class.bytes(levels.allowed));
            sums.missing_waiting += class.bytes(levels.allowed).saturating_sub(class.bytes(levels.loaded));
            if let Some(told) = before.is((file, texture.index), path << 15 | u64::from(texture.index), number, levels, now) {
                tell(told, class);
            }
        }
    }
    for told in before.ends(now) {
        tell(told, Class(&classes[usize::from(told.class) * CLASS..][..CLASS]));
    }
    Some(sums)
}

pub(super) fn sample(before: &mut Before) {
    let (base, now) = (BASE.load(Acquire), Instant::now());
    if base == 0 || before.last.is_some_and(|last| now - last < EVERY) {
        return;
    }
    before.last = Some(now);
    let (Ok(hooks), Some(mips)) = (crate::engine::places(), larp_game::mips::mips(crate::title::BUILD)) else { return };
    let Some(places) = &hooks.mip_counts else { return };
    let sums = look(base, places, mips.globals.files, before, now, |told, class| {
        let [width, height] = class.size().map(u64::from);
        let Levels { wanted, allowed, loaded, .. } = told.levels;
        note!(TextureChange {
            texture: told.name,
            from: told.from.into(),
            to: told.to.into(),
            wanted: wanted.into(),
            allowed: allowed.into(),
            loaded: loaded.into(),
            levels: class.entries().into(),
            width,
            height,
            missing: class.bytes(wanted).saturating_sub(class.bytes(loaded)),
            lasted: told.lasted.as_nanos() as u64,
        });
    });
    if let Some(sums) = sums {
        let word = |place: usize, length| copy(base + place, length).unwrap_or(vec![0; length]);
        note!(Textures {
            wanted: sums.states[..4].iter().sum(),
            for_budget: sums.states[usize::from(BUDGET)],
            waiting: sums.states[usize::from(WAITS)],
            on_their_way: sums.states[usize::from(ON_ITS_WAY)],
            missing_for_budget: sums.missing_for_budget,
            missing_waiting: sums.missing_waiting,
            groups: sums.groups,
            groups_held_back: sums.held_back,
            pressed: word(places.pressure, 1)[0].into(),
            reserve: u64_at(&word(places.reserve, 8), 0).unwrap_or(0),
            unread: sums.unread,
        });
    }
    let [asked, first_ones, entries, pages, busy, added, over_budget, full] = COUNTS.each_ref().map(|n| n.load(Relaxed));
    note!(TextureQueue { asked, first_ones, entries, pages, busy, added, over_budget, full });
}

// ---- Why something waits --------------------------------------------------------------------------------------------------------------------

/// Asked whether a texture may be queued; not, for each of four reasons; queued; not, for want of budget; for want of room in the queue.
static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static ORIGINAL: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static PLACES: OnceLock<&'static MipCounts> = OnceLock::new();

type Eligible = unsafe extern "system" fn(u64, u64, usize, u64, u64) -> u64;
type Add = unsafe extern "system" fn(usize, usize, u64, u64) -> u64;

/// Lets the journal read the tables, and listens where textures are queued, if this level has something for it.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    if !wants::<tequila_journal::kinds::Textures>() {
        return;
    }
    let Some(places) = crate::engine::places().ok().and_then(|hooks| hooks.mip_counts.as_ref()) else {
        super::not_available("no table of textures for this build; they are not followed");
        return;
    };
    // (Before the hooks: each works without the other.)
    let _ = PLACES.set(places);
    BASE.store(base, Release);
    let ours = [
        (&places.eligible, eligible as *const () as usize, "what lets a texture be queued"),
        (&places.add_entry, add as *const () as usize, "what queues a texture"),
    ];
    for ((f, ours, what), original) in ours.into_iter().zip(&ORIGINAL) {
        // SAFETY: by contract; ours hands on what theirs is given and gives back.
        if let Err(why) = unsafe { crate::engine::before(base, f, ours, original, what) } {
            super::not_available(&format!("{why}; why textures wait is not counted"));
        }
    }
}

/// The first of the engine's reasons that holds, as a place in [`COUNTS`]: too many first ones, entries or pages in the job, or the texture is busy.
fn reason([first_ones, entries, pages]: [u32; 3], limits: [u32; 3], first: bool) -> usize {
    match () {
        () if first && first_ones >= limits[0] => 1,
        () if entries >= limits[1] => 2,
        () if pages > limits[2] => 3,
        () => 4,
    }
}

unsafe extern "system" fn eligible(class: u64, slot: u64, job: usize, levels: u64, force: u64) -> u64 {
    // SAFETY: the engine's call, handed on as it is. Only after a no is read what it has just read itself: the job, the slot, the class and the limits.
    unsafe {
        let original: Eligible = std::mem::transmute(ORIGINAL[0].load(Acquire));
        let back = original(class, slot, job, levels, force);
        let _inside = Inside::of(Part::Queue);
        COUNTS[0].fetch_add(1, Relaxed);
        super::way::asks(slot as u16, back as u8 != 0);
        if back as u8 == 0
            && let Some(places) = PLACES.get()
        {
            let base = BASE.load(Acquire);
            let limits = ((base + places.limits) as *const [u32; 3]).read_unaligned();
            let now = [0x90, 0x70, 0x74].map(|place| ((job + place) as *const u32).read_unaligned());
            let slot = ((base + places.slots) as *const usize).read() + SLOT * usize::from(slot as u16);
            let whole = ((base + places.classes + CLASS * (class as usize & 0xFFF) + 4) as *const u32).read() >> 24 & 7;
            let first = ((slot + 12) as *const u8).read() == 0 || whole >= u32::from(levels as u8);
            COUNTS[if force as u8 != 0 { 4 } else { reason(now, limits, first) }].fetch_add(1, Relaxed);
        }
        back
    }
}

/// The slot of the engine's texture there, and its number ([`super::way::number`]).
///
/// # Safety
/// It is one the engine has.
unsafe fn whose(texture: usize) -> Option<(u16, u64)> {
    let files = larp_game::mips::mips(crate::title::BUILD)?.globals.files;
    // SAFETY: the caller's: its file's record begins with where the file's textures lie, and has the hash of its path.
    unsafe {
        let file = ((BASE.load(Acquire) + files + 8 * usize::from(((texture + 4) as *const u8).read())) as *const usize).read();
        if file == 0 {
            return None;
        }
        let index = texture.checked_sub((file as *const usize).read())? / 8;
        Some((((texture + 6) as *const u16).read(), super::way::number(((file + 36) as *const u32).read_unaligned(), u32::try_from(index).ok()?)))
    }
}

unsafe extern "system" fn add(job: usize, texture: usize, levels: u64, priority: u64) -> u64 {
    // SAFETY: the engine's call, handed on as it is.
    let back = unsafe {
        let original: Add = std::mem::transmute(ORIGINAL[1].load(Acquire));
        original(job, texture, levels, priority)
    };
    let _inside = Inside::of(Part::Queue);
    COUNTS[5 + (back as u32 as usize).min(2)].fetch_add(1, Relaxed);
    // SAFETY: as above; the engine has just read all of it itself.
    if back as u32 == 0 && wants::<tequila_journal::kinds::TextureWay>()
        && let Some((slot, number)) = unsafe { whose(texture) }
    {
        super::way::queued(slot, number);
    }
    back
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with<const N: usize>(parts: &[(usize, &[u8])]) -> [u8; N] {
        let mut bytes = [0; N];
        parts.iter().for_each(|(place, part)| bytes[*place..place + part.len()].copy_from_slice(part));
        bytes
    }

    #[test]
    fn a_group_is_held_back_when_its_cap_is_below_what_it_wants() {
        let group = |wanted: u8, cap: u8| Group::of(&with::<16>(&[(8, &0xFFFC_0005_u32.to_le_bytes()), (13, &[1 | wanted << 1 | 7 << 4]), (14, &[1 | cap << 1])])).unwrap();
        assert_eq!(group(3, 1), Group { root: 5, wanted: 3, cap: 1 });
        assert_eq!([(3, 1), (1, 3), (2, 2), (4, 0)].map(|(wanted, cap)| group(wanted, cap).held_back()), [true, false, false, false]);
    }

    #[test]
    fn a_texture_has_its_file_its_place_and_what_it_is_allowed() {
        let texture = |band: u32| Texture::of(&with::<16>(&[(4, &(5 << 29 | 2 << 26 | band << 23 | 200 << 15 | 0x7001).to_le_bytes())])).unwrap();
        assert_eq!(texture(2), Texture { file: 200, index: 0x7001, allowed: 3 });
        assert_eq!([0, 3, 4].map(|band| texture(band).allowed), [1, 4, 0]);
        assert_eq!([(3, 6), (3, 2), (0, 5), (4, 5)].map(|(band, entries)| levels(band, entries)), [4, 2, 1, 0]);
    }

    #[test]
    fn levels_take_what_the_engine_counts_for_them() {
        // Four levels, the two smallest of which load whole; pages of each from the finest on, and where each begins.
        let words = |all: [u16; 4]| all.map(u16::to_le_bytes).concat();
        let bytes = with::<56>(&[(4, &(2u32 << 24 | 4).to_le_bytes()), (8, &words([1024, 512, 0, 0])), (24, &words([80, 16, 0, 0])), (32, &words([256, 64, 20, 5])), (40, &[1])]);
        let class = Class(&bytes);
        assert_eq!((class.entries(), class.size()), (4, [1024, 512]));
        assert_eq!([0, 1, 2, 3, 4, 9].map(|levels| class.bytes(levels) >> 12), [0, 5, 20, 80, 336, 336]);
        assert_eq!(Class(&[0; 56]).bytes(3), 0);
        assert_eq!(Class(&with::<56>(&[(0, &0x1000_0000_u32.to_le_bytes()), (4, &[4])])).entries(), 5);
    }

    #[test]
    fn a_slot_shows_what_is_there_and_no_more_than_it_may() {
        let of = |texture: u8, asked, queued, resident| slot(&with::<16>(&[(0, &[texture]), (12, &[asked, queued, resident])])).unwrap();
        assert_eq!([of(1, 3, 4, 3), of(1, 2, 2, 4), of(0, 3, 3, 3)], [[4, 3], [2, 2], [3, 0]]);
    }

    #[test]
    fn a_tree_is_walked_whole_and_not_forever() {
        let node = |before: u32, after: u32, own: &[u16]| {
            let own = own.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
            let high = (before >> 16 | after >> 16 << 2) as u8;
            with::<48>(&[(0x20, &(before as u16).to_le_bytes()), (0x22, &(after as u16).to_le_bytes()), (0x24, &[high, (own.len() / 2 - 1) as u8]), (0x26, &own)])
        };
        let read = |number| match number {
            1 => Some(node(0x2_0002, 0x1_0003, &[10, 11, 12, 13])),
            0x2_0002 => Some(node(0, 0, &[5])),
            0x1_0003 => Some(node(0, 0, &[20, 21])),
            7 => Some(node(7, 7, &[1])),
            _ => None,
        };
        let all = |root, mut left| {
            let mut found = Vec::new();
            let whole = walk(root, &mut left, read, |n| found.push(n));
            found.sort_unstable();
            (whole, found.len(), found.first().copied(), left)
        };
        assert_eq!(all(1, 10), (true, 7, Some(5), 7));
        assert_eq!((all(0, 10), all(9, 10)), ((true, 0, None, 10), (false, 0, None, 9)));
        assert_eq!(all(7, 10).0, false, "one that names itself");
    }

    #[test]
    fn what_is_in_a_textures_way() {
        let state = |wanted, allowed, queued, loaded| Levels { wanted, allowed, queued, loaded }.state();
        assert_eq!([state(4, 4, 4, 4), state(4, 2, 2, 2), state(4, 4, 2, 2), state(4, 4, 4, 2), state(0, 0, 3, 3)], [FINE, BUDGET, WAITS, ON_ITS_WAY, NOT_WANTED]);
        // (Both: it is not there yet even as coarse as it may be. And one that is still finer than it may be.)
        assert_eq!([state(4, 3, 3, 2), state(2, 2, 2, 4)], [ON_ITS_WAY, FINE]);
    }

    #[test]
    fn only_textures_that_lack_something_are_told_and_how_long_they_did() {
        let mut before = Before::default();
        let start = Instant::now();
        let mut look = |s: u64, levels: Option<[u8; 4]>| {
            let now = start + Duration::from_secs(s);
            before.looks += 1;
            let mut told: Vec<_> = levels.into_iter().filter_map(|[wanted, allowed, queued, loaded]| before.is((1, 2), 77, 3, Levels { wanted, allowed, queued, loaded }, now)).collect();
            told.append(&mut before.ends(now));
            told.iter().map(|t| (t.from, t.to, t.lasted.as_secs())).collect::<Vec<_>>()
        };
        assert_eq!(look(0, Some([2, 2, 2, 2])), [], "fine from the start");
        assert_eq!(look(1, Some([4, 4, 2, 2])), [(FINE, WAITS, 1)]);
        assert_eq!(look(2, Some([4, 4, 4, 2])), [(WAITS, ON_ITS_WAY, 1)]);
        assert_eq!(look(5, Some([4, 4, 4, 2])), []);
        assert_eq!(look(6, Some([4, 4, 4, 4])), [(ON_ITS_WAY, FINE, 4)]);
        assert_eq!(look(7, Some([4, 3, 3, 3])), [(FINE, BUDGET, 1)]);
        assert_eq!(look(8, Some([4, 2, 2, 2])), [(BUDGET, BUDGET, 1)], "less than before");
        assert_eq!(look(9, None), [(BUDGET, NOT_WANTED, 2)]);
        assert_eq!(look(10, None), []);
        assert_eq!(look(11, Some([4, 4, 0, 0])), [(NOT_WANTED, WAITS, 0)], "new, and not there");
    }

    /// All tables together, laid out as the engine has them, in room of our own.
    #[test]
    fn a_look_through_all_the_tables() {
        let places = crate::engine::places().unwrap().mip_counts.as_ref().unwrap();
        let files = larp_game::mips::mips(crate::title::BUILD).unwrap().globals.files;
        // (Only what is written in it takes memory.)
        let mut image = vec![0u8; 0x9D0_0000];
        let base = image.as_ptr() as usize;
        let mut put = |place: usize, bytes: &[u8]| image[place..place + bytes.len()].copy_from_slice(bytes);
        let mut kept: Vec<Vec<u8>> = Vec::new();
        let mut keep = |bytes: Vec<u8>| {
            kept.push(bytes);
            kept.last().unwrap().as_ptr() as usize
        };
        let mut pool = |things: Vec<u8>, size: usize, taken: Vec<u8>| {
            let count = things.len() / size;
            let (first, taken) = (keep(things), keep(taken));
            keep(with::<0x30>(&[(0, &first.to_le_bytes()), (8, &(size as u32).to_le_bytes()), (12, &(count as u32).to_le_bytes()), (0x28, &taken.to_le_bytes())]).to_vec())
        };
        // Two groups and one that is not taken: the first wants the finest and may have band 1, the second has what it wants.
        let group = |root: u32, wanted: u8, cap: u8| with::<16>(&[(8, &root.to_le_bytes()), (13, &[wanted << 1]), (14, &[cap << 1])]);
        let groups = pool([group(1, 3, 1), group(9, 3, 0), group(2, 2, 3)].concat(), 16, vec![0b101]);
        // Textures 1 to 3 in file 5: the first two are the first group's, of the third nobody is held back.
        let texture = |index: u32, band: u32| with::<16>(&[(4, &(band << 23 | 5 << 15 | index).to_le_bytes())]);
        let textures = pool([texture(40, 1), texture(41, 2), texture(43, 2)].concat(), 16, vec![0b111]);
        let nodes = pool([with::<48>(&[(0x25, &[1]), (0x26, &[1, 0, 2, 0])]), with::<48>(&[(0x26, &[3, 0])])].concat(), 48, vec![0b11]);
        // Slot 1: two levels there. Slot 2: three wait, two are there and three queued. The third texture has none.
        let slot = |queued: u8, there: u8| with::<16>(&[(0, &[1]), (12, &[there, queued, there])]);
        let slots = keep([[0; 16], slot(2, 2), slot(3, 2)].concat());
        let info = |slot: u16| with::<8>(&[(0, &7u32.to_le_bytes()), (4, &[4]), (6, &slot.to_le_bytes())]);
        let infos = keep([vec![0; 8 * 40], info(1).to_vec(), info(2).to_vec(), vec![0; 8], info(0).to_vec()].concat());
        let record = keep(with::<56>(&[(0, &infos.to_le_bytes()), (36, &0xABCD_u32.to_le_bytes())]).to_vec());
        let class = with::<56>(&[(0, &7u32.to_le_bytes()), (4, &(4u32 << 24 | 4).to_le_bytes()), (8, &[0, 4, 0, 2]), (32, &[64, 0, 16, 0, 4, 0, 1, 0])]);
        for (place, to) in [(POOLS[0], groups), (POOLS[1], textures), (POOLS[2], nodes), (places.slots, slots), (INFOS + 8 * 5, infos), (files + 8 * 4, record)] {
            put(place, &to.to_le_bytes());
        }
        put(SLOTS, &3u32.to_le_bytes());
        put(places.classes + 7 * CLASS, &class);

        let (mut before, now) = (Before::default(), Instant::now());
        let mut told = Vec::new();
        let sums = look(base, places, files, &mut before, now, |t, class| told.push((t, class.size()))).unwrap();
        told.sort_by_key(|(t, _)| t.name);
        let name = |index: u64| 0xABCD << 15 | index;
        let tells = |index, to, [wanted, allowed, queued, loaded]: [u8; 4]| {
            (Told { name: name(index), class: 7, from: NOT_WANTED, to, levels: Levels { wanted, allowed, queued, loaded }, lasted: Duration::ZERO }, [1024, 512])
        };
        assert_eq!(told, [tells(40, BUDGET, [4, 2, 2, 2]), tells(41, ON_ITS_WAY, [4, 3, 3, 2]), tells(43, WAITS, [3, 3, 0, 0])]);
        assert_eq!((sums.states, sums.groups, sums.held_back, sums.unread), ([0, 1, 1, 1, 0], 2, 1, 0));
        // Held back: from 2 levels to 4 and from 3 to 4. Not there: from 2 to 3, and all 3.
        assert_eq!((sums.missing_for_budget >> 12, sums.missing_waiting >> 12), (60 + 48, 12 + 16));
        // Nothing has changed since: nothing is told.
        told.clear();
        look(base, places, files, &mut before, now, |t, class| told.push((t, class.size()))).unwrap();
        assert_eq!(told, []);
        assert!(look(there_is_nothing().as_ptr() as usize, places, files, &mut before, now, |_, _| ()).is_none(), "before the engine has made them");
        // A file that has other textures than these is not theirs.
        image[files + 8 * 4..][..8].copy_from_slice(&nodes.to_le_bytes());
        let sums = look(base, places, files, &mut before, now, |_, _| ()).unwrap();
        assert_eq!((sums.states, sums.unread), ([0; 5], 3));
        drop(image);
    }

    fn there_is_nothing() -> Vec<u8> {
        vec![0; 0x9D0_0000]
    }

    #[test]
    fn the_first_reason_that_holds_is_the_engines() {
        let limits = [2, 10, 100];
        assert_eq!(reason([2, 10, 101], limits, true), 1);
        assert_eq!(reason([2, 10, 101], limits, false), 2);
        assert_eq!(reason([1, 9, 101], limits, true), 3);
        assert_eq!(reason([1, 9, 100], limits, true), 4);
    }

    #[test]
    fn a_bad_address_only_fails() {
        let there = [7u8; 40];
        assert_eq!(copy(there.as_ptr() as usize, 40).as_deref(), Some(&there[..]));
        assert!(copy(0, 8).is_none() && copy(0x1_0000, 8).is_none() && copy(usize::MAX - 64, 8).is_none());
    }
}
