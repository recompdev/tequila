//! The title moves its faces with a small network that runs on the card. Four of its operations ask for one group of
//! threads for each row of a matrix, in y, and a matrix may have more rows than the 65,535 groups D3D12 allows there.
//!
//! - *Join*: two matrices side by side.
//! - *Slice*: part of a matrix.
//! - *Gather*: the rows (or columns) that a list names.
//! - *Scatter*: each element to the row (or column) that a second matrix names.
//!
//! Such a pass is recorded in parts here. The matrices lie in one long buffer of 16-bit elements, and an operation's
//! constants say where each begins, in units of eight elements. So a part begins at a multiple of eight rows: there,
//! whatever the width, a row begins at a whole unit. Only those beginnings move from part to part (for a slice, its
//! first row too), and they are set with the title's own functions. Program, resources and every address read or
//! written stay the same, and no part writes what another reads or writes.
//!
//! A pass whose constants do not say that y counts rows goes on as it is, with a line in the log. So does every pass
//! that is not too tall, after one comparison. `LARP_FIX_TALL_DISPATCH=0` turns it off.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use super::edits::{Edit, How, apply, branches, keep};
use crate::engine::title_code::{Site, to_say};

/// The most groups of a pass in one direction.
const MOST: u32 = 65_535;
/// Elements in a unit, so rows in a step.
const UNIT: u32 = 8;
/// The rows of a part: as many whole steps as are allowed.
const PART: u32 = MOST - MOST % UNIT;
/// The most constants an operation has.
const WORDS: usize = 9;
type Constants = [u32; WORDS];

/// In the frame of the function all eight passes are in: the constants.
const CONSTANTS_AT: usize = 0x70;
/// In the list: for each slot a number for constants set word by word, and whether there is anything to submit.
const SLOTS: usize = 0x70C0;
const WORKED: usize = 0x1_21A4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Join,
    Slice,
    Gather,
    Scatter,
}

impl Operation {
    /// How many constants it has.
    const fn words(self) -> usize {
        match self {
            Self::Join => 9,
            Self::Slice => 8,
            Self::Gather => 7,
            Self::Scatter => 6,
        }
    }

    /// What each constant grows by for every eight rows; none if `c` does not say that there are `rows` of them.
    fn steps(self, c: &Constants, rows: u32) -> Option<Constants> {
        let mut steps = Constants::default();
        let in_rows = match self {
            // To, first, second; rows; width of the first, -, width of the second, -; side by side.
            Self::Join => {
                steps[..3].copy_from_slice(&[c[4].wrapping_add(c[6]), c[4], c[6]]);
                c[3] == rows && c[8] != 0
            }
            // To, from; rows, width; rows and width of the source; first row, first column.
            Self::Slice => {
                steps[0] = c[3];
                steps[6] = UNIT;
                c[2] == rows
            }
            // To, from, list; rows and width of the source; length of the list; whether it names columns. (The title
            // has other programs for widths up to four, and those do not stand.)
            Self::Gather if c[6] != 0 => {
                // Each row takes the same columns.
                steps[..3].copy_from_slice(&[c[5], c[4], 0]);
                c[3] == rows && c[5] > 4
            }
            Self::Gather => {
                // Any row may be named. The list has 32 bits for each.
                steps[..3].copy_from_slice(&[c[4], 0, 2]);
                c[5] == rows && c[4] > 4
            }
            // To, from, list; width of the result; width of the source and the list, which has 32 bits for each
            // element; whether it names columns. It does not say its rows.
            Self::Scatter => {
                steps[..3].copy_from_slice(&[if c[5] != 0 { c[3] } else { 0 }, c[4], c[4].wrapping_mul(2)]);
                true
            }
        };
        in_rows.then_some(steps)
    }
}

/// The parts of a pass over `rows`: how many rows each has, and its constants. The first has the title's.
fn parts(c: Constants, steps: Constants, rows: u32) -> impl Iterator<Item = (u32, Constants)> {
    (0..rows).step_by(PART as usize).map(move |from| {
        // (The programs count in 32 bits, and so does this.)
        let at = |k: usize| c[k].wrapping_add(steps[k].wrapping_mul(from / UNIT));
        (PART.min(rows - from), std::array::from_fn(at))
    })
}

/// A pass: where its constants are set, where it is asked for, and what it is.
struct Pass {
    /// `lea r8, [rsp+0x70]; mov r9d, bytes; mov edx, edi; shr esi, 2`.
    set: Site,
    /// `mov rcx, rsi; mov byte [rsi+0x121a4], 1; call dispatch`, with one group in z.
    asked: Site,
    what: Operation,
}

macro_rules! pass {
    ($what:ident, $set:literal, $bytes:literal, $asked:literal, [$($call:literal),+]) => {
        Pass {
            set: Site {
                at: $set,
                bytes: &[0x4C, 0x8D, 0x44, 0x24, 0x70, 0x41, 0xB9, $bytes, 0, 0, 0, 0x89, 0xFA, 0xC1, 0xEE, 0x02],
            },
            asked: Site {
                at: $asked,
                bytes: &[0x48, 0x89, 0xF1, 0xC6, 0x86, 0xA4, 0x21, 0x01, 0, 0x01, $($call),+],
            },
            what: Operation::$what,
        }
    };
}

static PASSES: [Pass; 8] = [
    pass!(Join, 0x4E8_2309, 0x24, 0x4E8_2365, [0xE8, 0xAC, 0x46, 0x1D, 0xFB]),
    pass!(Join, 0x4E8_4B2F, 0x24, 0x4E8_4BA1, [0xE8, 0x70, 0x1E, 0x1D, 0xFB]),
    pass!(Slice, 0x4E8_17AF, 0x20, 0x4E8_180F, [0xE8, 0x02, 0x52, 0x1D, 0xFB]),
    pass!(Slice, 0x4E8_3F8C, 0x20, 0x4E8_3FF4, [0xE8, 0x1D, 0x2A, 0x1D, 0xFB]),
    pass!(Gather, 0x4E8_09EE, 0x1C, 0x4E8_0A49, [0xE8, 0xC8, 0x5F, 0x1D, 0xFB]),
    pass!(Gather, 0x4E8_3132, 0x1C, 0x4E8_318C, [0xE8, 0x85, 0x38, 0x1D, 0xFB]),
    pass!(Scatter, 0x4E8_12AE, 0x18, 0x4E8_130A, [0xE8, 0x07, 0x57, 0x1D, 0xFB]),
    pass!(Scatter, 0x4E8_3A3D, 0x18, 0x4E8_3AB0, [0xE8, 0x61, 0x2F, 0x1D, 0xFB]),
];

/// `call store; mov rcx, rbx; mov edx, edi; mov r8, rax; call bind; mov word [rbx+rsi*2+0x70c0], 0`: how one of them
/// has its constants set.
const STORE: Site = Site { at: 0x4E8_0A01, bytes: &[0xE8, 0x5A, 0xCA, 0xFB, 0xFF] };
const BIND: Site = Site {
    at: 0x4E8_0A06,
    bytes: &[0x48, 0x89, 0xD9, 0x89, 0xFA, 0x49, 0x89, 0xC0, 0xE8, 0x0D, 0x84, 0xF2, 0xFF],
};
const SAID: Site = Site { at: 0x4E8_0A13, bytes: &[0x66, 0xC7, 0x84, 0x73, 0xC0, 0x70, 0, 0, 0, 0] };

/// `(list, x, y, z)`.
type Dispatch = extern "system" fn(usize, u32, u32, u32) -> usize;
/// `(list, slot, constants, bytes)`: where they were put.
type Store = extern "system" fn(usize, u32, *const u32, usize) -> usize;
/// `(list, slot, where)`.
type Bind = extern "system" fn(usize, u32, usize);

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The title's function for a pass, which the renderer may have taken over.
static DISPATCH: AtomicUsize = AtomicUsize::new(0);

/// What a part is recorded with.
trait Record {
    fn constants(&mut self, words: &[u32]);
    fn dispatch(&mut self, rows: u32);
}

/// Records all of a pass, in parts if it can be.
fn record(what: Operation, c: Constants, rows: u32, slot: u32, to: &mut impl Record) -> bool {
    // (Without a slot the title set no constants, and there is nothing to move.)
    let Some(steps) = what.steps(&c, rows).filter(|_| slot != 0) else {
        to.dispatch(rows);
        return false;
    };
    for (i, (rows, constants)) in parts(c, steps, rows).enumerate() {
        if i > 0 {
            to.constants(&constants[..what.words()]);
        }
        to.dispatch(rows);
    }
    true
}

/// The title's list, with the number of groups across.
struct List {
    at: usize,
    slot: u32,
    x: u32,
}

impl Record for List {
    fn constants(&mut self, words: &[u32]) {
        let base = BASE.load(Ordering::Relaxed);
        // SAFETY: the two functions that the code compared before calls for this, on the thread that records the list;
        // and the two fields of the list that the same code sets behind them.
        unsafe {
            let store: Store = std::mem::transmute(base + branches(&STORE));
            let bind: Bind = std::mem::transmute(base + branches(&BIND));
            bind(self.at, self.slot, store(self.at, self.slot, words.as_ptr(), size_of_val(words)));
            ((self.at + SLOTS + 2 * (self.slot as usize >> 2)) as *mut u16).write(0);
            ((self.at + WORKED) as *mut u8).write(1);
        }
    }

    fn dispatch(&mut self, rows: u32) {
        // SAFETY: the function the title's call names.
        let dispatch: Dispatch = unsafe { std::mem::transmute(DISPATCH.load(Ordering::Relaxed)) };
        dispatch(self.at, self.x, rows, 1);
    }
}

/// A pass that is too tall: its list, the groups across with the slot of its constants in the upper half, its rows, and
/// the stack as the title's call left it.
///
/// # Safety
/// From [`asked`] only.
unsafe extern "system" fn tall(list: usize, x_and_slot: u64, rows: u32, stack: *const usize) {
    static TALL: AtomicU64 = AtomicU64::new(0);
    // SAFETY: the address the call returns to, and behind it the title's frame.
    let (back, frame) = unsafe { (stack.read(), stack.add(1) as usize) };
    let (x, slot) = (x_and_slot as u32, (x_and_slot >> 32) as u32);
    let mut to = List { at: list, slot: slot & 0xFFFF, x };
    let call = back.wrapping_sub(BASE.load(Ordering::Relaxed));
    let Some(pass) = PASSES.iter().find(|p| p.asked.at + p.asked.bytes.len() == call) else {
        return to.dispatch(rows);
    };
    let mut c = Constants::default();
    let words = pass.what.words();
    // SAFETY: the title has the constants there, as many as the code compared before hands on.
    unsafe { std::ptr::copy_nonoverlapping((frame + CONSTANTS_AT) as *const u32, c.as_mut_ptr(), words) };
    let cut = record(pass.what, c, rows, to.slot, &mut to);
    let times = TALL.fetch_add(1, Ordering::Relaxed) + 1;
    if !cut {
        tracing::warn!(what = ?pass.what, x, rows, slot, constants = ?&c[..words], "tall compute pass: not one of rows, left whole");
    } else if to_say(times) {
        tracing::info!(what = ?pass.what, x, rows, times, "tall compute pass: recorded in parts");
    }
}

/// In place of the title's function at the eight calls. Each has one group in z and the slot of its constants in `edi`.
#[unsafe(naked)]
unsafe extern "system" fn asked() {
    core::arch::naked_asm!(
        "cmp r8d, {most}",
        "ja 2f",
        "jmp qword ptr [rip + {dispatch}]",
        "2:",
        "mov eax, edi",
        "shl rax, 32",
        "mov edx, edx",
        "or rdx, rax",
        "mov r9, rsp",
        "jmp {tall}",
        most = const MOST,
        dispatch = sym DISPATCH,
        tall = sym tall,
    )
}

pub(super) fn sites() -> Vec<&'static Site> {
    PASSES.iter().flat_map(|p| [&p.set, &p.asked]).chain([&STORE, &BIND, &SAID]).collect()
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn place(base: usize) -> Result<(), String> {
    let dispatch = branches(&PASSES[0].asked);
    if PASSES.iter().any(|p| branches(&p.asked) != dispatch) {
        return Err("the passes go to different functions".into());
    }
    BASE.store(base, Ordering::Relaxed);
    DISPATCH.store(base + dispatch, Ordering::Release);
    let mut edits: Vec<Edit> = PASSES.iter().map(|p| keep(&p.set)).collect();
    edits.extend([&STORE, &BIND, &SAID].map(keep));
    let hook = asked as *const () as usize;
    edits.extend(PASSES.iter().map(|p| Edit { site: &p.asked, how: How::Call(hook) }));
    // SAFETY: by contract; `asked` leaves every register as the function it stands in for.
    unsafe { apply(base, &edits) }
}

#[cfg(test)]
mod tests {
    use super::Operation::{Gather, Join, Scatter, Slice};
    use super::*;
    use crate::engine::title_code::image::Image;

    const HEIGHTS: [u32; 7] = [MOST + 1, PART + UNIT, 2 * PART, 2 * PART + 1, 130_777, 200_001, 1 << 20];

    /// Every kind of pass with so many rows.
    fn passes(rows: u32) -> [(Operation, Constants); 6] {
        [
            (Join, [1000, 9000, 70_000, rows, 12, 12, 20, 20, 1]),
            (Slice, [500, 4000, rows, 24, rows + 77, 40, 13, 4, 0]),
            (Gather, [100, 2000, 300_000, 64, 28, rows, 0, 0, 0]),
            (Gather, [100, 2000, 300_000, rows, 28, 16, 1, 0, 0]),
            (Scatter, [7, 5000, 90_000, 44, 12, 0, 0, 0, 0]),
            (Scatter, [7, 5000, 90_000, 44, 12, 1, 0, 0, 0]),
        ]
    }

    /// The elements of the buffer where row `row` begins in each matrix of a pass, and the row of the source.
    fn places(what: Operation, c: &Constants, row: u64) -> [u64; 4] {
        let w = |k: usize| u64::from(c[k]);
        let at = |k: usize, width: u64| w(k) * u64::from(UNIT) + row * width;
        match what {
            Join => [at(0, w(4) + w(6)), at(1, w(4)), at(2, w(6)), 0],
            Slice => [at(0, w(3)), w(1), 0, w(6) + row],
            Gather if c[6] != 0 => [at(0, w(5)), at(1, w(4)), w(2), 0],
            Gather => [at(0, w(4)), w(1), at(2, 2), 0],
            Scatter => [if c[5] != 0 { at(0, w(3)) } else { w(0) }, at(1, w(4)), at(2, 2 * w(4)), 0],
        }
    }

    #[test]
    fn every_row_of_every_part_lies_where_the_title_has_it() {
        for rows in HEIGHTS {
            for (what, c) in passes(rows) {
                let steps = what.steps(&c, rows).unwrap();
                let mut row = 0u64;
                for (i, (own, constants)) in parts(c, steps, rows).enumerate() {
                    assert!((1..=MOST).contains(&own));
                    assert!(i > 0 || constants == c, "the first part has the title's constants");
                    for at in 0..u64::from(own) {
                        assert_eq!(places(what, &constants, at), places(what, &c, row), "{what:?} {rows}: {row}");
                        row += 1;
                    }
                    // Counts, widths and the direction stay.
                    let moves: &[usize] = if what == Slice { &[0, 6] } else { &[0, 1, 2] };
                    assert!((0..WORDS).all(|k| moves.contains(&k) || constants[k] == c[k]));
                }
                assert_eq!(row, u64::from(rows));
            }
        }
    }

    #[derive(Default)]
    struct Heard(Vec<Result<u32, Vec<u32>>>);

    impl Record for Heard {
        fn constants(&mut self, words: &[u32]) {
            self.0.push(Err(words.to_vec()));
        }
        fn dispatch(&mut self, rows: u32) {
            self.0.push(Ok(rows));
        }
    }

    #[test]
    fn constants_are_set_between_the_parts_and_as_many_as_the_operation_has() {
        for (what, c) in passes(130_777) {
            let mut heard = Heard::default();
            assert!(record(what, c, 130_777, 36, &mut heard));
            let [Ok(PART), Err(words), Ok(65_249)] = &heard.0[..] else { panic!("{what:?}: {:?}", heard.0) };
            assert_eq!(words.len(), what.words());
        }
    }

    #[test]
    fn what_is_not_one_group_a_row_goes_on_whole() {
        let rows = 130_777;
        let [join, slice, gather, columns, scatter, _] = passes(rows);
        let with = |(what, mut c): (Operation, Constants), k: usize, v: u32| {
            c[k] = v;
            (what, c, 36)
        };
        for (what, c, slot) in [
            with(join, 3, rows - 1),
            with(join, 8, 0),
            with(slice, 2, 1),
            with(gather, 5, 9),
            with(gather, 4, 4),
            with(columns, 3, 9),
            with(columns, 5, 4),
            (scatter.0, scatter.1, 0),
        ] {
            let mut heard = Heard::default();
            assert!(!record(what, c, rows, slot, &mut heard), "{what:?}");
            assert_eq!(heard.0, [Ok(rows)], "{what:?}");
        }
    }

    /// The calls themselves, from a frame like the title's, with functions of ours behind them.
    #[test]
    fn each_call_reaches_the_card_in_parts_and_leaves_the_rest_alone() {
        use std::sync::Mutex;
        #[derive(Debug, PartialEq)]
        enum Said {
            Pass(usize, [u32; 3]),
            Stored(usize, u32, Vec<u32>),
            Bound(usize, u32, usize),
        }
        static SAID_SO: Mutex<Vec<Said>> = Mutex::new(Vec::new());
        extern "system" fn dispatch(list: usize, x: u32, y: u32, z: u32) -> usize {
            SAID_SO.lock().unwrap().push(Said::Pass(list, [x, y, z]));
            0
        }
        extern "system" fn store(list: usize, slot: u32, words: *const u32, bytes: usize) -> usize {
            // SAFETY: what the caller says.
            let words = unsafe { std::slice::from_raw_parts(words, bytes / 4) }.to_vec();
            SAID_SO.lock().unwrap().push(Said::Stored(list, slot, words));
            0xABCD
        }
        extern "system" fn bind(list: usize, slot: u32, at: usize) {
            SAID_SO.lock().unwrap().push(Said::Bound(list, slot, at));
        }

        const SLOT: u32 = 36;
        let image = Image::new(&sites());
        let go = |to: usize| [&[0xFF, 0x25, 0, 0, 0, 0][..], &to.to_le_bytes()].concat();
        image.write(branches(&PASSES[0].asked), &go(dispatch as *const () as usize));
        image.write(branches(&STORE), &go(store as *const () as usize));
        image.write(branches(&BIND), &go(bind as *const () as usize));
        // SAFETY: the test's own image, of which nothing runs yet.
        unsafe { place(image.base) }.unwrap();

        // A function around a call: (list, x, y, constants). It has the title's frame and registers.
        #[rustfmt::skip]
        let before = [
            0x56, 0x57,                               // push rsi; push rdi
            0x48, 0x81, 0xEC, 0xC8, 0, 0, 0,          // sub rsp, 0xc8
            0x48, 0x89, 0xCE,                         // mov rsi, rcx
            0xBF, SLOT as u8, 0, 0, 0,                // mov edi, SLOT
            0xC4, 0xC1, 0x7E, 0x6F, 0x01,             // vmovdqu ymm0, [r9]
            0xC5, 0xFE, 0x7F, 0x44, 0x24, 0x70,       // vmovdqu [rsp+0x70], ymm0
            0x41, 0x8B, 0x41, 0x20,                   // mov eax, [r9+0x20]
            0x89, 0x84, 0x24, 0x90, 0, 0, 0,          // mov [rsp+0x90], eax
            0x41, 0xB9, 1, 0, 0, 0,                   // mov r9d, 1
            0xC5, 0xF8, 0x77,                         // vzeroupper
            0xE9, 0, 0, 0, 0,                         // jmp to the call
        ];
        // mov eax, edi; add rsp, 0xc8; pop rdi; pop rsi; ret
        let after = [0x89, 0xF8, 0x48, 0x81, 0xC4, 0xC8, 0, 0, 0, 0x5F, 0x5E, 0xC3];
        let rows = 130_777;
        for pass in &PASSES {
            let c = passes(rows).into_iter().find(|(what, _)| *what == pass.what).unwrap().1;
            let begin = 0x5000_000 + (pass.asked.at & 0xF_FFFF);
            let mut code = before.to_vec();
            let end = code.len();
            code[end - 4..].copy_from_slice(&((pass.asked.at as i64 - (begin + end) as i64) as i32).to_le_bytes());
            image.write(begin, &code);
            image.write(pass.asked.at + pass.asked.bytes.len(), &after);
            let mut list = vec![0xEEu8; WORKED + 0x10];
            let at = list.as_mut_ptr() as usize;
            // SAFETY: the code just written, for this signature.
            let ask: extern "system" fn(usize, u32, u32, *const u32) -> u32 =
                unsafe { std::mem::transmute(image.base + begin) };

            assert_eq!(ask(at, 3, MOST, c.as_ptr()), SLOT);
            assert_eq!(std::mem::take(&mut *SAID_SO.lock().unwrap()), [Said::Pass(at, [3, MOST, 1])]);

            assert_eq!(ask(at, 3, rows, c.as_ptr()), SLOT);
            let second = parts(c, pass.what.steps(&c, rows).unwrap(), rows).nth(1).unwrap().1;
            assert_eq!(
                std::mem::take(&mut *SAID_SO.lock().unwrap()),
                [
                    Said::Pass(at, [3, PART, 1]),
                    Said::Stored(at, SLOT, second[..pass.what.words()].to_vec()),
                    Said::Bound(at, SLOT, 0xABCD),
                    Said::Pass(at, [3, rows - PART, 1]),
                ],
                "{:?}",
                pass.what
            );
            // SAFETY: the list the code wrote to.
            let list = unsafe { std::slice::from_raw_parts(at as *const u8, WORKED + 0x10) };
            let slot = SLOTS + 2 * (SLOT as usize >> 2);
            assert_eq!((&list[slot..slot + 2], list[WORKED]), (&[0u8, 0][..], 1));
            assert!(list[slot + 2..WORKED].iter().chain(&list[..slot]).all(|&b| b == 0xEE));
        }
    }
}
