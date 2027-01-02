//! The order of a frame's lamps (`+0x355D660`), the same to the last row in a fraction of the work. `LARP_LAMP_SORT=0` leaves it as the game has it.
//!
//! The draw list orders its lamps by where the light of each begins along the view. The game does it with its library's sort of rows of 32 bytes, and
//! each comparison works both lamps out again: twice how far the lamp is along the view, and twice how far its light reaches, from four lines of the
//! cache each. On the way it notes where the farthest light ends.
//!
//! Here both are worked out once for each lamp, sixteen, eight or one at a time ([`keys`]). Then the same sort goes over the keys alone
//! ([`order`]), so lamps that begin at the same place come out in the game's order too, and last each row is moved to its place once.
//! Which width is the fastest on this processor is tried at the start ([`pick`]).
//!
//! On made-up lamps, beside the game's own on an i9-12900K: 32 in 1.1 us in place of 6.2, 128 in 6.8 in place of 53. Two lamps take 0.15 us longer. Not
//! measured in the game. No processor with AVX-512 has run the sixteen lanes yet: at the start they have to come to the same order, or are left out.
//!
//! What this does not do goes to the game's own function, before anything has been changed: more rows than the caller has room for, a lamp whose numbers
//! are none, and a sort that goes so wrong that the library would turn to its second way.
//!
//! The place of the call, the idea of keys worked out once in lanes, and the trial of the widths at the start ([`pick`]) are from EngineHook
//! (GPL-3.0-or-later, `lamps`). The keys and the sort are written from the game's own code.
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use super::title_code;
use keys::{Form, Lamps, View};
use order::Key;

mod keys;
mod order;
mod pick;

#[cfg(test)]
mod tests;

const SWITCH: &str = "LARP_LAMP_SORT";

/// `(first, end, how many, view)`.
const SORT: usize = 0x355_D660;
/// How far a lamp's light reaches: `(lamp)`.
const REACH: usize = 0x4E6_95B0;
/// The half it multiplies with.
const HALF: usize = 0x5FC_6EDC;
/// How the sort moves rows out of the way of one.
const SHIFTS: usize = 0x503_AE80;
/// Where the draw list prepares the view and calls [`SORT`]: the only call of it from outside.
const PREPARES: usize = 0x16C_854C;
const CALL: usize = 0x16C_85A7;
const CALL_BYTES: [u8; 5] = [0xE8, 0xB4, 0x50, 0xE9, 0x01];
/// The address of the lamps.
const LAMPS: usize = 0x6B4_D758;

/// Everything this stands in for, and what it takes for granted about the call.
const CODE: [(usize, usize); 5] = [(SORT, 0x2759), (REACH, 0x3D), (HALF, 4), (PREPARES, 0x60), (SHIFTS, 0x17)];
const HASH: &str = "1a8038afc4eef3d1b2647b4b57ccd22434d987954416d96cc6b91a68bafecf0e";

/// A lamp's place in the list. The first number of it says which lamp it is.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
struct Row([u32; 8]);

/// So many the caller has room for.
const MOST: usize = 512;

type Sort = unsafe extern "system" fn(*mut Row, *mut Row, isize, *const View);

static BASE: AtomicUsize = AtomicUsize::new(0);
static FORM: AtomicU8 = AtomicU8::new(Form::One as u8);

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(SWITCH, "the order of a frame's lamps", "it takes longer", || place(base));
}

fn place(base: usize) -> Result<(), String> {
    super::anim_walk::same_code(base, &CODE, HASH)?;
    let forms = keys::forms();
    if forms.is_empty() {
        return Err("this processor has no AVX2 and FMA".into());
    }
    let (form, times) = pick::fastest(forms);
    tracing::info!("the engine: the lamps' keys: {form:?} ({})", pick::in_words(&times));
    FORM.store(form as u8, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    // SAFETY: a direct call whose bytes were just compared; `sort` has the signature of the function called there and is never freed.
    unsafe { larp_loader::call_site(base + CALL, &CALL_BYTES, sort as *const () as usize) }.map_err(|e| e.to_string())
}

/// In place of [`SORT`] where the draw list calls it.
unsafe extern "system" fn sort(first: *mut Row, end: *mut Row, depth: isize, view: *const View) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the game's own arguments: `first` to `end` are its rows, each of a lamp of its own, and nobody else has them or the view now.
    unsafe {
        let lamps = Lamps(((base + LAMPS) as *const *const u8).read());
        let count = (end as isize - first as isize) / size_of::<Row>() as isize;
        let done = usize::try_from(count).is_ok_and(|count| count <= MOST && {
            sorted(Form::from(FORM.load(Ordering::Relaxed)), lamps, std::slice::from_raw_parts_mut(first, count), depth, &*view)
        });
        if !done {
            std::mem::transmute::<usize, Sort>(base + SORT)(first, end, depth, view);
        }
    }
}

/// Puts `rows` in order and notes where the farthest light ends. No: nothing has been changed, and the game has to do it.
///
/// # Safety
/// Each row names one of `lamps`, `view.farthest` can be written, and the processor has `form`.
unsafe fn sorted(form: Form, lamps: Lamps, rows: &mut [Row], depth: isize, view: &View) -> bool {
    if rows.len() < 2 {
        // (Without a comparison the game does nothing at all.)
        return true;
    }
    // SAFETY: by contract.
    let before = unsafe { view.farthest.read() };
    let mut near = [0.0; MOST];
    // SAFETY: by contract; there are as many places as rows, as both are at most `MOST`.
    let Some(far) = (rows.len() <= MOST && before > 0.0).then(|| unsafe { keys::work_out(form, lamps, rows, view, &mut near) }).flatten() else { return false };
    let mut keys = [Key { near: 0.0, row: 0 }; MOST];
    let keys = &mut keys[..rows.len()];
    for (n, (key, near)) in keys.iter_mut().zip(near).enumerate() {
        *key = Key { near, row: n as u32 };
    }
    if !order::sort(keys, depth) {
        return false;
    }
    order::carry_out(keys, rows);
    // SAFETY: by contract.
    unsafe { view.farthest.write(if before > far { before } else { far }) };
    true
}
