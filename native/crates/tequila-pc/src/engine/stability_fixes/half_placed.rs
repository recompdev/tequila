//! The things the title places in the world lie in a pool, which has a word for each place: the next free place, or a
//! mark for "taken". Whoever walks the pool goes by the marks. The maker takes a place, marks it at once, and only
//! then makes the thing, and until nearly the end of that the thing's address at +0xc38 is none. The step that clears
//! the world after a jump runs beside the one that places things. In that moment it finds the mark, writes through
//! that address and ends the game.
//!
//! The mark now comes last, with the maker's last step (the store of the thing's number at +0xa80). Before it the
//! place is neither free nor taken, so nobody touches it. `LARP_FIX_HALF_PLACED=0` turns it off.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use super::edits::{Edit, How, apply, branches, keep, names};
use crate::engine::title_code::Site;
use crate::title::get;

/// `mov rsi, rcx; mov rcx, [pool]`.
const POOL: Site = Site { at: 0xE5_0F46, bytes: &[0x48, 0x89, 0xCE, 0x48, 0x8B, 0x0D, 0xC0, 0xDC, 0x1F, 0x09] };
/// `mov eax, [rcx+0x30]; mov r8, [rcx+0x28]; or [r8+r9*4], eax`: the mark. Nothing reads `eax` or `r8` behind it
/// before they are made anew.
const MARK: Site = Site { at: 0xE5_0F92, bytes: &[0x8B, 0x41, 0x30, 0x4C, 0x8B, 0x41, 0x28, 0x43, 0x09, 0x04, 0x88] };
/// The same length of nothing.
const NO_MARK: [u8; 11] = [0x66, 0x66, 0x66, 0x0F, 0x1F, 0x84, 0, 0, 0, 0, 0];
/// `call store`, then `mov rax, rdi` and the way out.
const LAST: Site = Site { at: 0xE5_1040, bytes: &[0xE8, 0xBB, 0x2E, 0x05, 0x04] };
const OUT: Site = Site { at: 0xE5_1045, bytes: &[0x48, 0x89, 0xF8, 0x48, 0x83, 0xC4, 0x28, 0x5F, 0x5E, 0xC3] };
/// `mov [rcx], rdx; ret`.
const STORE: Site = Site { at: 0x4EA_3F00, bytes: &[0x48, 0x89, 0x11, 0xC3] };

const POOL_AT: usize = names(POOL.at, POOL.bytes, 6, 0);
/// In the pool: where its words are, and the mark.
const WORDS: usize = 0x28;
const TAKEN: usize = 0x30;

static BASE: AtomicUsize = AtomicUsize::new(0);

/// In place of the maker's last step: `number` in the thing gets its `place`, and then the place its mark.
unsafe extern "system" fn ready(number: *mut u64, place: u64) {
    // SAFETY: the maker's own arguments; `place` is what it took from this pool a moment ago, so its word is there and
    // nobody else's to write.
    unsafe {
        number.write(place);
        let pool = get::<usize>(BASE.load(Ordering::Relaxed) + POOL_AT);
        let word = get::<usize>(pool + WORDS) + 4 * place as usize;
        // (Released: who sees the mark sees all of the thing.)
        (*(word as *const AtomicU32)).fetch_or(get::<u32>(pool + TAKEN), Ordering::Release);
    }
}

pub(super) fn sites() -> Vec<&'static Site> {
    vec![&POOL, &MARK, &LAST, &OUT, &STORE]
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn place(base: usize) -> Result<(), String> {
    const { assert!(branches(&LAST) == STORE.at) };
    BASE.store(base, Ordering::Relaxed);
    let edits = [
        keep(&POOL),
        keep(&OUT),
        keep(&STORE),
        // (The new mark first: a place that is marked twice is no worse than one marked once.)
        Edit { site: &LAST, how: How::Call(ready as *const () as usize) },
        Edit { site: &MARK, how: How::Bytes(NO_MARK.to_vec()) },
    ];
    // SAFETY: by contract; `ready` has the signature of the step it stands in for and does it.
    unsafe { apply(base, &edits) }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    /// Where the title's maker begins.
    pub const MAKER: usize = 0xE5_0F40;
    pub const THING: usize = 0xC90;
    pub const MARKED: u32 = 0x8000_0000;

    /// A pool as the title has it, with `free` as the place it gives next and `next` behind that.
    pub struct Pool {
        pub words: Vec<u32>,
        pub things: Vec<u8>,
        pub head: Box<[u64; 8]>,
    }

    impl Pool {
        pub fn new(places: usize, free: u32, next: u32) -> Self {
            let (mut words, mut things) = (vec![0u32; places], vec![0u8; THING * places]);
            // (The bits above the place are the turn of the word, which a handle is compared with.)
            words[free as usize] = next | 5 << 17;
            let mut head = Box::new([0u64; 8]);
            head[0] = things.as_mut_ptr() as u64;
            head[1] = THING as u64 | (places as u64) << 32;
            head[4] = u64::from(free);
            head[5] = words.as_mut_ptr() as u64;
            head[6] = u64::from(MARKED);
            Self { words, things, head }
        }

        pub fn word(&self, place: usize) -> u32 {
            // SAFETY: the pool's own; the title's code may have changed it.
            unsafe { self.words.as_ptr().add(place).read_volatile() }
        }
    }

    #[test]
    fn the_last_step_stores_the_number_and_marks_the_place() {
        let image = Image::new(&sites());
        // SAFETY: the test's own image, of which nothing runs.
        unsafe { place(image.base) }.unwrap();
        assert_eq!(image.read(MARK.at, NO_MARK.len()), NO_MARK);
        let pool = Pool::new(8, 3, 6);
        image.write(POOL_AT, &(&raw const *pool.head as usize).to_le_bytes());
        let now = image.read(LAST.at, 5);
        let way = names(LAST.at, &now, 1, 0);
        let mut number = u64::MAX;
        // SAFETY: what the call now leads to, with the pool it looks in.
        unsafe {
            let ready: unsafe extern "system" fn(*mut u64, u64) = std::mem::transmute(image.base.wrapping_add(way));
            ready(&mut number, 3);
        }
        assert_eq!(number, 3);
        assert_eq!(pool.word(3), MARKED | 6 | 5 << 17, "all but the mark stays");
        assert!((0..8).filter(|&p| p != 3).all(|p| pool.word(p) == 0));
    }
}
