//! Room in the two lists of what a picture gives back (records of its GPU pools, and of its draws).
//!
//! They have 40,000 places each and nobody looks whether one is left (see [`super::record_room`]).
//! They move to a block of ours with 262,144 places each. Active by default; set `LARP_RELEASE_LISTS=0`
//! before launch to keep the title's own 40,000-entry lists.
//!
//! Adapted from Rum (`37a5c331a0`), originally Coroq (`f0fef15e`, GPL-3.0-or-later).

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

const SWITCH: &str = "LARP_RELEASE_LISTS";

const BUILT: usize = 40_000;
const ROOM: usize = 1 << 18;
const HEAD: usize = 8;
const ENTRY: usize = 4;
const FRAMES: usize = 2;

const OPERATION: usize = 7;
type Use = (usize, [u8; 3]);

struct List {
    what: &'static str,
    first: usize,
    count: usize,
    addressed: [Use; 2],
    framed: [Use; 2],
}

const LISTS: [List; 2] = [
    List {
        what: "records of its GPU pools",
        first: 0x8F2_3D30,
        count: 0x8FC_0174,
        addressed: [(0xB_44B5, [0x4C, 0x8D, 0x0D]), (0x524_4DC6, [0x48, 0x8D, 0x3D])],
        framed: [(0xB_44D3, [0x4D, 0x69, 0xC0]), (0x524_4DE6, [0x48, 0x69, 0xC0])],
    },
    List {
        what: "draw records",
        first: 0x8F7_1F50,
        count: 0x8FC_0178,
        addressed: [(0xB_4485, [0x4C, 0x8D, 0x05]), (0x524_4EA3, [0x48, 0x8D, 0x35])],
        framed: [(0xB_449A, [0x48, 0x69, 0xD2]), (0x524_4EBD, [0x48, 0x69, 0xC0])],
    },
];

const FRAME_ENDS: usize = 0x524_4D50;
const FRAME_ENDS_ENTRY: [u8; 6] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x54];

static TITLE: AtomicUsize = AtomicUsize::new(0);
static FRAME_ENDS_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static MOST: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static PAST_BUILT: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

const fn frame_bytes(entries: usize) -> usize {
    HEAD + ENTRY * entries
}

const fn list_bytes(entries: usize) -> usize {
    FRAMES * frame_bytes(entries)
}

struct Change {
    at: usize,
    old: [u8; OPERATION],
    new: [u8; OPERATION],
}

fn operation(head: [u8; 3], value: i32) -> [u8; OPERATION] {
    let mut code = [0; OPERATION];
    code[..3].copy_from_slice(&head);
    code[3..].copy_from_slice(&value.to_le_bytes());
    code
}

fn addressing(at: usize, head: [u8; 3], to: usize) -> Option<[u8; OPERATION]> {
    i32::try_from(to as i64 - (at + OPERATION) as i64).ok().map(|displacement| operation(head, displacement))
}

fn changes(base: usize, block: usize) -> Option<Vec<Change>> {
    let mut changes = Vec::new();
    for (k, list) in LISTS.iter().enumerate() {
        let home = block + k * list_bytes(ROOM);
        for (rva, head) in list.addressed {
            let at = base + rva;
            changes.push(Change { at, old: addressing(at, head, base + list.first)?, new: addressing(at, head, home)? });
        }
        for (rva, head) in list.framed {
            let of = |entries| operation(head, frame_bytes(entries) as i32);
            changes.push(Change { at: base + rva, old: of(BUILT), new: of(ROOM) });
        }
    }
    Some(changes)
}

unsafe fn enlarge(base: usize) -> Result<usize, String> {
    let block = larp_loader::near_data(base + LISTS[0].first, LISTS.len() * list_bytes(ROOM)).map_err(|e| e.to_string())?;
    let changes = changes(base, block).ok_or("the block of ours is out of reach")?;
    // SAFETY: verified idle image mapped at `base`; all RVAs lie within the title image.
    let mismatch = |c: &&Change| unsafe { std::slice::from_raw_parts(c.at as *const u8, OPERATION) } != c.old;
    if let Some(other) = changes.iter().find(mismatch) {
        return Err(format!("title+{:#x} is not the code read for them", other.at - base));
    }
    for (k, change) in changes.iter().enumerate() {
        // SAFETY: exact original bytes were checked above and again by `larp_loader::patch`.
        if let Err(e) = unsafe { larp_loader::patch(change.at, &change.old, &change.new) } {
            for done in &changes[..k] {
                let _ = unsafe { larp_loader::patch(done.at, &done.new, &done.old) };
            }
            return Err(e.to_string());
        }
    }
    Ok(block)
}

fn note(list: usize, count: usize) {
    let most = MOST[list].fetch_max(count, Ordering::Relaxed).max(count);
    if count <= BUILT {
        return;
    }
    let times = PAST_BUILT[list].fetch_add(1, Ordering::Relaxed) + 1;
    if times.is_power_of_two() {
        tracing::info!(
            count,
            most,
            times,
            "release lists: a frame gave back more {} than the {BUILT} the title's own list holds; it would have written past its end",
            LISTS[list].what
        );
    }
}

extern "system" fn frame_ends() {
    let base = TITLE.load(Ordering::Relaxed);
    for (k, list) in LISTS.iter().enumerate() {
        // SAFETY: `TITLE` holds the mapped image base verified before patching.
        note(k, unsafe { ((base + list.count) as *const u32).read_volatile() } as usize);
    }
    // SAFETY: original entry point saved by `larp_loader::detour`.
    let original: extern "system" fn() = unsafe { std::mem::transmute(FRAME_ENDS_ORIGINAL.load(Ordering::Acquire)) };
    original();
}

/// Moves both per-frame GPU release lists from 40,000 to 262,144 entries unless `LARP_RELEASE_LISTS=0`.
///
/// # Safety
/// The title image of this build is mapped at `base` and no title code has run yet.
pub(super) unsafe fn install(base: usize) -> bool {
    const WITHOUT: &str = "the title's lists of the records a frame gives back hold 40,000 each, whose end it does not check";
    if !super::enabled(SWITCH) {
        tracing::info!("release lists: off ({SWITCH}=0); {WITHOUT}");
        return false;
    }
    // SAFETY: by contract.
    let block = match unsafe { enlarge(base) } {
        Ok(block) => block,
        Err(e) => {
            tracing::warn!("release lists: not enlarged: {e}; {WITHOUT}");
            return false;
        }
    };
    TITLE.store(base, Ordering::Relaxed);
    tracing::info!(
        home = format_args!("{block:#x}"),
        "release lists: the title's two lists of the records a frame gives back moved to a block of {} MiB, {ROOM} records a \
         frame instead of {BUILT} ({SWITCH}=0 disables)",
        (LISTS.len() * list_bytes(ROOM)) >> 20
    );
    let hook = frame_ends as *const () as usize;
    // SAFETY: by contract; entry bytes are verified before detouring.
    if let Err(e) = unsafe { larp_loader::detour(base + FRAME_ENDS, &FRAME_ENDS_ENTRY, &[], hook, &FRAME_ENDS_ORIGINAL) } {
        tracing::warn!("release lists: the frames past {BUILT} records are not counted: {e}");
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_layout_and_relocations_fit_in_i32_displacements() {
        assert_eq!(frame_bytes(BUILT), 160_008);
        assert_eq!(list_bytes(BUILT), 320_016);
        assert_eq!(LISTS[1].first - LISTS[0].first, list_bytes(BUILT) + 0x10);
        assert_eq!(frame_bytes(ROOM), 1_048_584);
        assert_eq!(LISTS.len() * list_bytes(ROOM), 4_194_336);
        let base = 0x1_4000_0000usize;
        let block = base + 0x0A00_0000;
        let all = changes(base, block).expect("displacements fit in i32");
        assert_eq!(all.len(), 8);
        // Verify each LEA old displacement points back to LISTS[k].first.
        for (k, list) in LISTS.iter().enumerate() {
            for (j, (rva, head)) in list.addressed.into_iter().enumerate() {
                let c = &all[k * 4 + j];
                assert_eq!(c.at, base + rva);
                assert_eq!(&c.old[..3], &head);
                let disp = i32::from_le_bytes(c.old[3..].try_into().unwrap());
                assert_eq!((c.at + OPERATION).wrapping_add_signed(disp as isize), base + list.first);
                let new_disp = i32::from_le_bytes(c.new[3..].try_into().unwrap());
                assert_eq!((c.at + OPERATION).wrapping_add_signed(new_disp as isize), block + k * list_bytes(ROOM));
            }
        }
    }
}
