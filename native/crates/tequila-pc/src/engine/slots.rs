//! More track slots than the title's twelve, so that more recording threads keep a context for asynchronous compute.
//!
//! Every context of the title takes a track slot (the dword at context + 0x12190, the lowest free bit of a mask of twelve): the render thread's, each
//! recording thread's, and each recording thread's context for asynchronous compute. What a slot indexes, read from the image with a data-flow pass
//! over the 133 functions that load it:
//!
//! 1. Twelve static arrays with an element for each slot. They are moved to memory of ours with room for [`SLOTS`] (`larp_loader::move_data`).
//! 2. A texture's state record: eight bytes for each slot and subresource, the slot first. So a longer record serves more slots with the title's
//!    code as it is: the record is made with room for [`SLOTS`]. The title's function that writes a first state into every entry keeps to its
//!    twelve slots, and [`first_states`] writes the same into the slots of ours after it: a target's record keeps its clear value in the sixteen
//!    bytes right behind the twelve slots' entries, which are now the first entries of slot 12 (and 13). So the slots 12 to 15 belong to nobody.
//! 3. Twelve numbers at the record's start, which only a graphics context's code uses (first use, and the kick's reset). They stay twelve: the
//!    graphics contexts keep the title's slots (the render thread's and eight threads' are nine), and the contexts for asynchronous compute get
//!    the slots from [`FIRST`] on. The title gives a slot back by shifting a bit into its 16-bit mask, which leaves such a slot alone.
//!
//! Nothing else: the slot is not compared with a number, not shifted into a mask but there, and not kept anywhere but in the context.

use std::cell::Cell;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

/// The slots the title's arrays and records have.
const BUILT: u32 = 12;
/// The slots the moved arrays and the longer records have room for.
const SLOTS: u32 = 32;
/// The first slot of a context for asynchronous compute: past the sixteen bits of the title's mask, and past a record's clear value.
const FIRST: u32 = 16;

/// The arrays: where, an element's bytes, how many instructions address it.
const ARRAYS: [(u32, u32, u32); 12] = [
    (0x75E_7EC0, 8, 2),
    (0x75E_7F20, 8, 2),
    (0x75E_8F34, 4, 5),
    (0x75E_8F80, 0x80, 5),
    (0x75E_9580, 0x1E0, 5),
    (0x766_3CF0, 0x288, 2),
    (0x918_8C70, 8, 3),
    (0x91A_C980, 8, 8),
    (0x9AB_3B80, 4, 92),
    (0x9AB_3BB0, 4, 81),
    (0x9AB_3BE0, 4, 80),
    (0x9AB_3C10, 8, 78),
];

/// In the record's maker, `lea eax, [rdi*4]; lea eax, [rax + rax*2]` (subresources times twelve; times eight follows): times [`SLOTS`].
const RECORD_LENGTH: (usize, [u8; 10], [u8; 10]) =
    (0x48_D845, [0x8D, 0x04, 0xBD, 0, 0, 0, 0, 0x8D, 0x04, 0x40], [0x89, 0xF8, 0xC1, 0xE0, 0x05, 0x0F, 0x1F, 0x44, 0x00, 0x00]);
/// `(texture, state)`: writes the first state into every entry of the texture's record, for the title's twelve slots. Its loop is not made longer:
/// the clear value behind the entries (written at 0x164EAA, read at 0x193E0AC, 0x193E0E1, 0x50A62C1 and 0x50A646F, each by the subresources
/// times 96) lies where a longer loop writes, and the function runs again for a record in use: the clear values of depth targets
/// would be written over, which tears the picture.
const FIRST_STATES_RVA: usize = 0x48_D940;
/// The pointer to the records' table, by a texture's number (the word at texture + 0x12, from one).
const RECORDS: usize = 0xA94_3AC0;
static FIRST_STATES: AtomicUsize = AtomicUsize::new(0);
/// `call 0x5eb21b0` at the end of a context's base constructor: takes the lowest free slot of the mask and writes it into the context.
const TAKE: (usize, [u8; 5]) = (0x1B4_D8F8, [0xE8, 0xB3, 0x48, 0x36, 0x04]);
const TAKE_RVA: usize = 0x5EB_21B0;
const SLOT_AT: usize = 0x12190;

static BASE: AtomicUsize = AtomicUsize::new(0);
static GIVEN: AtomicU32 = AtomicU32::new(0);

thread_local! {
    /// This thread is inside the title's maker of a context for asynchronous compute.
    static ASYNC: Cell<bool> = const { Cell::new(false) };
}

/// Lent contexts for asynchronous compute get track slots of their own, up to six of them: with seven recording threads the title's twelve leave four.
/// `LARP_PC_TRACK_SLOTS=0`: the title's twelve are all there is.
pub(super) fn wanted() -> bool {
    unless_off(std::env::var("LARP_PC_TRACK_SLOTS").ok().as_deref())
}

fn unless_off(value: Option<&str>) -> bool {
    !value.map(str::trim).is_some_and(|v| ["0", "off", "false", "no"].iter().any(|off| v.eq_ignore_ascii_case(off)))
}

/// Whether contexts for asynchronous compute get slots of ours. (No longer once one did not.)
pub(super) fn placed() -> bool {
    PLACED.load(Ordering::Acquire)
}

/// The arrays to move, with their room.
pub(super) fn arrays() -> impl Iterator<Item = larp_loader::Moved> {
    ARRAYS.into_iter().map(|(rva, element, sites)| larp_loader::Moved { rva, len: element * BUILT, room: element * SLOTS, sites, extra: &[], fields: &[] })
}

/// The longer record and the slots of ours, once [`arrays`] are moved. On an error the title's twelve are all there is: a longer record alone
/// changes nothing it does.
///
/// # Safety
/// `base` is this build's image, before the title runs.
pub(super) unsafe fn place(base: usize) -> Result<(), String> {
    BASE.store(base, Ordering::Release);
    // SAFETY: by contract; each patch compares the bytes it replaces. The length first: the writing of the first states needs it.
    unsafe {
        larp_loader::patch(base + RECORD_LENGTH.0, &RECORD_LENGTH.1, &RECORD_LENGTH.2).map_err(|e| format!("a state record's length not patched: {e}"))?;
        let end = larp_loader::function_ends(base, &[FIRST_STATES_RVA as u32])[0].ok_or("a state record's first states: the function's end not found")?;
        larp_loader::detour_found(base + FIRST_STATES_RVA, base + end as usize, first_states as *const () as usize, &FIRST_STATES)
            .map_err(|e| format!("a state record's first states not replaced: {e}"))?;
        larp_loader::call_site(base + TAKE.0, &TAKE.1, take as *const () as usize).map_err(|e| format!("a context's slot not replaced: {e}"))?;
    }
    PLACED.store(true, Ordering::Release);
    Ok(())
}

static PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// In place of the title's taking of a slot: one of ours for a context made inside [`making_async`], the title's own for every other.
extern "system" fn take(context: usize) {
    if ASYNC.with(Cell::get) {
        if let Some(slot) = next(&GIVEN) {
            // SAFETY: the context the title is constructing: the field the function this stands in for writes.
            unsafe { ((context + SLOT_AT) as *mut u32).write(slot) };
            tracing::info!("track slots: {slot} for a context of asynchronous compute");
            return;
        }
        // (The records have no room for more: one of the title's, which `making_async` then finds.)
    }
    // SAFETY: the function the call named, with its argument.
    let title: extern "system" fn(usize) = unsafe { std::mem::transmute(BASE.load(Ordering::Acquire) + TAKE_RVA) };
    title(context)
}

/// The next slot of ours, if the records have room for one more.
fn next(given: &AtomicU32) -> Option<u32> {
    given.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < SLOTS - FIRST).then_some(n + 1)).ok().map(|n| FIRST + n)
}

/// The entries of the slots of ours in a record of `count` subresources: from, to.
fn ours(count: usize) -> (usize, usize) {
    (count * FIRST as usize, count * SLOTS as usize)
}

/// In place of the title's writing of first states: the title's own for its twelve slots, then the same state for the slots of ours.
extern "system" fn first_states(texture: usize, state: u32) {
    // SAFETY: the function's moved start with its arguments; then the record it has just written, as it finds it, which the maker made with room
    // for `SLOTS`. An entry is eight bytes, the state first; the record lies at a multiple of eight.
    unsafe {
        let title: extern "system" fn(usize, u32) = std::mem::transmute(FIRST_STATES.load(Ordering::Acquire));
        title(texture, state);
        let number = usize::from(((texture + 0x12) as *const u16).read());
        if number == 0 {
            return;
        }
        let record = ((((BASE.load(Ordering::Acquire) + RECORDS) as *const usize).read() + number * 8 - 8) as *const usize).read();
        if record == 0 {
            return;
        }
        let count = usize::from(((record + 0x80) as *const u16).read());
        if count == 0 {
            return;
        }
        let entries = (record + 0x84) as *mut u32;
        let first = entries.read();
        let (from, to) = ours(count);
        for entry in from..to {
            entries.add(entry * 2).write(first);
        }
    }
}

/// Runs the title's maker of a context for asynchronous compute, so that the context it constructs gets a slot of ours. One that did not has one of the
/// title's twelve, which is as good. But those run out with as many contexts as ours are for: from then on [`placed`] says no, and whoever makes them has
/// to stop where the title's do.
pub(super) fn making_async(make: impl FnOnce() -> usize) -> usize {
    if !placed() {
        return make();
    }
    let before = GIVEN.load(Ordering::Acquire);
    ASYNC.with(|a| a.set(true));
    let made = make();
    ASYNC.with(|a| a.set(false));
    if strays(made, before, GIVEN.load(Ordering::Acquire)) {
        PLACED.store(false, Ordering::Release);
        tracing::warn!("track slots: a context for asynchronous compute has none of ours; no more are made than the title's twelve allow");
    }
    made
}

/// Whether a context was made (`made`) that took none of ours, of which `before` and `after` were given.
fn strays(made: usize, before: u32, after: u32) -> bool {
    made != 0 && after != before.wrapping_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_of_ours_are_wanted_unless_somebody_says_no() {
        assert!([None, Some(""), Some("1"), Some("on")].into_iter().all(unless_off));
        assert!(!["0", " Off", "false ", "NO"].into_iter().any(|v| unless_off(Some(v))));
    }

    #[test]
    fn slots_that_run_out_and_contexts_without_one_end_nothing() {
        let given = AtomicU32::new(0);
        let all: Vec<_> = std::iter::from_fn(|| next(&given)).collect();
        assert_eq!(all, (FIRST..SLOTS).collect::<Vec<_>>());
        assert_eq!((next(&given), given.load(Ordering::Relaxed)), (None, SLOTS - FIRST), "none past the records' end, however often it is asked");
        assert!(!strays(0x1000, 2, 3) && strays(0x1000, 2, 2));
        assert!(!strays(0, 2, 2), "no context, no slot");
        // Without slots of ours the maker runs as it is.
        assert_eq!((placed(), making_async(|| 7)), (false, 7));
    }

    #[test]
    fn arrays_lie_apart_and_patches_keep_their_length() {
        let mut ranges: Vec<(u32, u32)> = arrays().map(|m| (m.rva, m.rva + m.len)).collect();
        ranges.sort_unstable();
        assert!(ranges.windows(2).all(|w| w[0].1 <= w[1].0));
        assert!(arrays().all(|m| m.room * BUILT == m.len * SLOTS && m.sites != 0));
        assert_eq!(arrays().map(|m| m.sites).sum::<u32>(), 363);
        assert!(FIRST >= 16 && FIRST + 6 <= SLOTS);
        // The clear value's two entries lie behind the title's twelve slots and before ours, whatever the count.
        assert!((1..=4096).all(|count| count * BUILT as usize + 2 <= ours(count).0 && ours(count).1 == count * SLOTS as usize));
    }
}
