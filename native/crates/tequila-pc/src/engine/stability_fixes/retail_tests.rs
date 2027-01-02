//! The fixes against the game's own program (`TEQUILA_TEST_PROGRAM=<its exe>` and `--include-ignored`; the file is only
//! read). It is laid out in memory, and of its code only the few functions named here run.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use super::{FIXES, half_placed, light_cache, save_first, view_corners};
use crate::engine::program_tests::lay_out;

fn write(base: usize, at: usize, bytes: &[u8]) {
    // SAFETY: a program laid out by a test, whose memory can be written.
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), (base + at) as *mut u8, bytes.len()) };
}

/// `jmp [rip]` to a function of the test's.
fn go(to: usize) -> Vec<u8> {
    [&[0xFF, 0x25, 0, 0, 0, 0][..], &to.to_le_bytes()].concat()
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn every_fix_fits_the_program_byte_for_byte() {
    let laid = lay_out();
    let read = |at: usize, len: usize| {
        // SAFETY: inside the program.
        unsafe { std::slice::from_raw_parts((laid.base + at) as *const u8, len) }.to_vec()
    };
    for fix in &FIXES {
        let sites = (fix.sites)();
        for site in &sites {
            assert_eq!(read(site.at, site.bytes.len()), site.bytes, "{} +{:#x}", fix.switch, site.at);
        }
        // SAFETY: the program of this build, of which nothing runs.
        unsafe { (fix.place)(laid.base) }.unwrap_or_else(|why| panic!("{}: {why}", fix.switch));
        assert!(sites.iter().any(|s| read(s.at, s.bytes.len()) != s.bytes), "{} changed nothing", fix.switch);
        // SAFETY: as above.
        assert!(unsafe { (fix.place)(laid.base) }.is_err(), "{} goes in twice", fix.switch);
    }
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_corners_are_the_titles_but_nearer_to_the_truth() {
    use view_corners::tests::{Corner, View, cameras, corners, seen};
    let laid = lay_out();
    let at = view_corners::sites()[0].at;
    // SAFETY: the title's function, which needs its arguments and a constant of the program.
    let title: Corner = unsafe { std::mem::transmute(laid.base + at) };
    let every: Vec<_> = cameras().map(|(view, _)| (View::of(&view), view)).collect();
    let ask = |corner: Corner| -> Vec<_> {
        every.iter().flat_map(|(stored, _)| corners().map(|at| stored.ask(corner, at))).collect()
    };
    let before = ask(title);
    // SAFETY: nothing of the program runs now.
    unsafe { view_corners::place(laid.base) }.unwrap();
    let after = ask(title);

    let mut worst = [0.0f64; 2];
    for (n, (old, new)) in before.iter().zip(&after).enumerate() {
        let (view, corner) = (&every[n / 4].1, corners()[n % 4]);
        // The same point, as far as the title's sum can tell: on the near plane that is far enough.
        let apart = (0..3).map(|k| f64::from(old[0][k] - new[0][k]).powi(2)).sum::<f64>().sqrt();
        assert!(apart < 1.0, "camera {}: the near points are {apart} m apart", n / 4);
        for (worst, far) in worst.iter_mut().zip([old[1], new[1]]) {
            let found = seen(view, far);
            *worst = worst.max((found[0] - corner[0]).hypot(found[1] - corner[1]));
        }
    }
    println!("the far corners are at most {:.2} pixels aside, ours {:.4}", worst[0], worst[1]);
    assert!(worst[1] < 0.5 && worst[1] < worst[0] / 10.0, "{worst:?}");
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_light_cache_is_made_with_the_rows_of_the_titles_table() {
    let laid = lay_out();
    // SAFETY: the program of this build; what the reset calls is the test's, but for the title's function for a row.
    unsafe {
        light_cache::place(laid.base).unwrap();
        for (setting, levels) in [(0, 3), (1, 5), (2, 5), (3, 5)] {
            let found = light_cache::tests::reset(laid.base, &|at, bytes| write(laid.base, at, bytes), 99, setting);
            assert_eq!(found, ([levels; 2], [0, 1]), "setting {setting}");
        }
    }
}

/// The title's own maker, whose constructor is the test's and looks at the mark.
#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn a_thing_is_marked_when_its_maker_returns_and_not_before() {
    use half_placed::tests::{MAKER, MARKED, Pool, THING};
    static WORD: AtomicUsize = AtomicUsize::new(0);
    static SEEN: AtomicU32 = AtomicU32::new(0);
    extern "system" fn construct(_: usize) {
        // SAFETY: a word of the test's pool.
        SEEN.store(unsafe { *(WORD.load(Ordering::Relaxed) as *const u32) }, Ordering::Relaxed);
    }
    const POOL_AT: usize = 0xA04_EC10;
    const CONSTRUCTOR: usize = 0xE5_1050;
    /// What the thing's addresses at +0xc38, +0xc40, +0xc28 and +0xc30 point into, by where the maker reads them.
    const ROWS: [usize; 4] = [0xE5_0FE5, 0xE5_0FFB, 0xE5_1013, 0xE5_1032];

    let laid = lay_out();
    let mut flags = vec![0xFFu8; 0x1000];
    write(laid.base, CONSTRUCTOR, &go(construct as *const () as usize));
    for at in ROWS {
        // SAFETY: the displacement of `mov` or `add` of a register and `[rip+d]`.
        let by = unsafe { ((laid.base + at + 3) as *const i32).read_unaligned() };
        write(laid.base, (at + 7).wrapping_add_signed(by as isize), &(flags.as_mut_ptr() as usize).to_le_bytes());
    }
    // SAFETY: the title's function: where the thing's place goes; the thing.
    let maker: extern "system" fn(*mut u32) -> usize = unsafe { std::mem::transmute(laid.base + MAKER) };
    let make = || {
        let pool = Pool::new(16, 5, 9);
        WORD.store(pool.words.as_ptr() as usize + 4 * 5, Ordering::Relaxed);
        write(laid.base, POOL_AT, &(&raw const *pool.head as usize).to_le_bytes());
        let mut place = u32::MAX;
        let thing = maker(&mut place);
        assert_eq!((place, thing), (5, pool.things.as_ptr() as usize + 5 * THING));
        // SAFETY: the thing the maker just made.
        assert_eq!(unsafe { ((thing + 0xA80) as *const u64).read_unaligned() }, 5);
        (SEEN.load(Ordering::Relaxed) & MARKED != 0, pool.word(5))
    };
    let whole = MARKED | 9 | 5 << 17;
    assert_eq!(make(), (true, whole), "the title marks it first");
    // SAFETY: nothing of the program runs now.
    unsafe { half_placed::place(laid.base) }.unwrap();
    assert_eq!(make(), (false, whole));
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_title_is_put_aside_after_its_save() {
    let laid = lay_out();
    // SAFETY: the program of this build; the routine behind the jump is the test's.
    unsafe {
        save_first::place(laid.base).unwrap();
        let told = save_first::tests::told_while_saving(laid.base, &|at, bytes| write(laid.base, at, bytes));
        assert_eq!(told, (10, 0x1234));
    }
}
