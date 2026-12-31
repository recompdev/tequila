//! Two of the title's own faults that come with slow frames and with much to draw, each put right where it happens and with no work before it.
//!
//! **Slow frames** (`LARP_SLOW_FRAMES=0` leaves the title's code). Once a frame the title looks whether what it waits for has come, and counts the
//! frames in which it has not. From the third on it stops at an `int3` (title+0x2279DAA) if nothing is left to ask for. Without a debugger that
//! ends the game, on cards that are short of memory above all. Behind the `int3` stands the jump to the function's own way out, which is all a
//! debugger would go on with: it is taken at once now.
//!
//! **The search for an instance** (`LARP_DRAW_SEARCH=0` goes back to [`super::view_guard`]'s way). What is drawn is looked up in the frame's map of
//! instances: groups of 16 control bytes and 16 entries. The search goes from group to group until the entry is there, and for an object that left
//! the map it never ends. `view_guard` keeps such a one out: before every search it makes the whole search itself. But the title's other lookups of
//! that map (title+0x56C6340) end by themselves, at the first group with a place that was never used (0x80). What fills the map
//! (title+0x554F7E0) puts an entry into the first such place on its way, takes no other, and lets no more than 87 of 100 fill up: behind such a
//! group the entry cannot be, and there always is one. This search has that test now too, where it goes on to the next group. A search that finds
//! its entry in its first group, as nearly all do, does nothing more than the title's own.
//!
//! The missing entry is looked for once more, as in `view_guard`, in case it came meanwhile; then this one thing is left out for this frame.
//!
//! Both from EngineHook (dfd0ad8, `title_fixes`: `slow_frame_break`, `draw_search.rs`; GPL-3.0-or-later), which has the first from Darner and names
//! Shiraz for the second. The second look, the line in the log and the comparison with what fills the map are Tequila's.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};

use super::title_code::{self, Site};

/// The end of the look at slow frames: `cmp al, 1; ja the int3; test bl, 1; je out; int3; jmp out`.
const SLOW: Site = Site { at: 0x227_9DA1, bytes: &[0x3C, 0x01, 0x77, 0x05, 0xF6, 0xC3, 0x01, 0x74, 0x97, 0xCC, 0xEB, 0x94] };
const SLOW_BREAK: usize = 0x227_9DAA;

/// Call before the game runs.
pub(super) fn slow_frames(base: usize) {
    if !super::enabled("LARP_SLOW_FRAMES") {
        return tracing::info!("the engine: slow frames in a row: as the game has it (LARP_SLOW_FRAMES)");
    }
    // SAFETY: the mapped program of the build, before any thread of the game runs.
    match unsafe { go_on_when_slow(base) } {
        Ok(()) => tracing::info!("the engine: slow frames in a row do not end the game"),
        Err(why) => tracing::warn!("the engine: slow frames in a row: left out: {why}; they can end the game"),
    }
}

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn go_on_when_slow(base: usize) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    unsafe {
        title_code::compare(base, &[&SLOW])?;
        larp_loader::patch(base + SLOW_BREAK, &[0xCC], &[0x90]).map_err(|e| e.to_string())
    }
}

/// The search from its start to the first entry that is no match: `(entity, object, item, mask, ..)`.
#[rustfmt::skip]
const SEARCH: Site = Site {
    at: 0x50E_B750,
    bytes: &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, // push r15, r14, r13, r12, rsi, rdi, rbp, rbx
        0x48, 0x83, 0xEC, 0x28, // sub rsp, 28h
        0x4C, 0x89, 0xC6, 0x49, 0x89, 0xD0, 0x89, 0xCF, // mov rsi, r8; mov r8, rdx; mov edi, ecx
        0x48, 0x85, 0xD2, 0x0F, 0x84, 0xCD, 0x02, 0x00, 0x00, // test rdx, rdx; je to NOTHING
        // The key: the object's place in its pool, the pool, and how often that place was given out.
        0x41, 0x0F, 0xB6, 0x48, 0x30, 0x48, 0x8D, 0x05, 0x43, 0x30, 0xAD, 0x05, 0x31, 0xD2, 0x4C, 0x8B, 0x14, 0xC8, 0x4C, 0x89, 0xC0, 0x83, 0xE1, 0x1F,
        0xC1, 0xE1, 0x11, 0x49, 0x2B, 0x02, 0x45, 0x8B, 0x5A, 0x08, 0x49, 0xF7, 0xF3, 0x49, 0x8B, 0x52, 0x28, 0x25, 0xFF, 0xFF, 0x01, 0x00, 0x8B, 0x14,
        0x82, 0x09, 0xC1, 0xC1, 0xE2, 0x05, 0x81, 0xE2, 0x00, 0x00, 0xC0, 0xFF, 0x09, 0xD1,
        // Its hash, in eax; the map's groups less one in r10d, the groups in rdx, the hash's low seven bits all over xmm0.
        0x89, 0xC8, 0x44, 0x8B, 0x15, 0x90, 0x44, 0x68, 0x03, 0x44, 0x0F, 0xB7, 0xA4, 0x24, 0x90, 0x00, 0x00, 0x00, 0x0F, 0xB6, 0xAC, 0x24, 0xA0, 0x00,
        0x00, 0x00, 0x44, 0x0F, 0xB6, 0xBC, 0x24, 0x98, 0x00, 0x00, 0x00, 0xC1, 0xE8, 0x10, 0x31, 0xC8, 0x69, 0xC0, 0x6B, 0xCA, 0xEB, 0x85, 0x41, 0xFF,
        0xCA, 0x89, 0xC2, 0xC1, 0xEA, 0x0D, 0x31, 0xC2, 0x69, 0xD2, 0x35, 0xAE, 0xB2, 0xC2, 0x89, 0xD0, 0xC1, 0xE8, 0x10, 0x31, 0xD0, 0x48, 0x8B, 0x15,
        0x55, 0x44, 0x68, 0x03, 0x41, 0x89, 0xC3, 0xC1, 0xE8, 0x07, 0x41, 0x80, 0xE3, 0x7F, 0xC4, 0xC1, 0x79, 0x6E, 0xC3, 0xC4, 0xE2, 0x79, 0x78, 0xC0,
        // ROUND: one group.
        0x44, 0x21, 0xD0, // and eax, r10d
        0x48, 0x8D, 0x1C, 0xC0, 0x48, 0xC1, 0xE3, 0x04, // lea rbx, [rax+rax*8]; shl rbx, 4
        0xC5, 0xF9, 0x74, 0x0C, 0x1A, 0xC5, 0x79, 0xD7, 0xD9, // vpcmpeqb xmm1, xmm0, [rdx+rbx]; vpmovmskb r11d, xmm1
        0x45, 0x85, 0xDB, 0x0F, 0x84, 0xA5, 0x01, 0x00, 0x00, // test r11d, r11d; je to the inc of NEXT
        0x48, 0x01, 0xD3, 0x45, 0x0F, 0xB7, 0xF3, // add rbx, rdx; movzx r14d, r11w
        0xF3, 0x45, 0x0F, 0xBC, 0xDE, 0x42, 0x39, 0x4C, 0xDB, 0x10, // tzcnt r11d, r14d; cmp [rbx+r11*8+10h], ecx
        0x0F, 0x85, 0x83, 0x01, 0x00, 0x00, // jne to NEXT
    ],
};
/// Behind the first moves, where the search can begin again: `rdx` and `r8` the object, `rsi` the item, `edi` the entity, `r9w` the mask.
const AGAIN: usize = 0x50E_B768;
const ROUND: usize = 0x50E_B80F;
/// The function's way out, which it also takes for an item that has nothing to add to.
#[rustfmt::skip]
const LEAVE: Site = Site {
    at: 0x50E_B910,
    bytes: &[
        0x48, 0x83, 0xC4, 0x28, // add rsp, 28h
        0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3, // pop them all; ret
    ],
};
#[rustfmt::skip]
const NEXT: Site = Site {
    at: 0x50E_B9C6,
    bytes: &[
        0xC4, 0xC2, 0x08, 0xF3, 0xCE, 0x0F, 0x85, 0x62, 0xFE, 0xFF, 0xFF, // blsr r14d, r14d; jne to the tzcnt
        0xFF, 0xC0, 0xE9, 0x37, 0xFE, 0xFF, 0xFF, // inc eax; jmp ROUND
    ],
};
/// The jump of [`NEXT`].
const NEXT_JUMP: usize = 0x50E_B9D3;
const NEXT_JUMP_CODE: [u8; 5] = [0xE9, 0x37, 0xFE, 0xFF, 0xFF];
/// The key of no object: `mov ecx, 1FFFFh`, and on with its hash.
const NOTHING: Site = Site { at: 0x50E_BA3E, bytes: &[0xB9, 0xFF, 0xFF, 0x01, 0x00, 0xE9, 0x67, 0xFD, 0xFF, 0xFF] };
/// What fills the map: a group's places never used, on if it has none, and more room once 87 of 100 are taken.
#[rustfmt::skip]
const FILL: Site = Site {
    at: 0x554_F86E,
    bytes: &[
        0xC4, 0xE2, 0x71, 0x08, 0xC9, 0xC5, 0xF9, 0xD7, 0xD9, // vpsignb xmm1, xmm1, xmm1; vpmovmskb ebx, xmm1
        0x85, 0xDB, 0x0F, 0x84, 0x97, 0x00, 0x00, 0x00, // test ebx, ebx; je to the next group
        0x41, 0x69, 0xF0, 0x70, 0x05, 0x00, 0x00, // imul esi, r8d, 16 * 87
        0x8B, 0x05, 0xC0, 0x03, 0x22, 0x03, // mov eax, [the map's entries]
        0x48, 0x69, 0xF6, 0x1F, 0x85, 0xEB, 0x51, 0x48, 0xC1, 0xEE, 0x25, // esi / 100
        0x39, 0xF0, 0x0F, 0x84, 0x82, 0x00, 0x00, 0x00, // cmp eax, esi; je to make room
    ],
};
const SITES: [&Site; 5] = [&SEARCH, &LEAVE, &NEXT, &NOTHING, &FILL];

/// The frame's map: how many groups (a power of two), and where they are.
const MAP_COUNT: usize = 0x876_FC48;
const MAP_GROUPS: usize = 0x876_FC50;
const GROUP: usize = 0x90;
const NEVER_USED: u8 = 0x80;

static BASE: AtomicUsize = AtomicUsize::new(0);
/// The addresses of [`ROUND`], [`LEAVE`] and [`AGAIN`].
static TO_ROUND: AtomicUsize = AtomicUsize::new(0);
static TO_LEAVE: AtomicUsize = AtomicUsize::new(0);
static TO_AGAIN: AtomicUsize = AtomicUsize::new(0);
/// How many were left out.
static ABSENT: AtomicU64 = AtomicU64::new(0);

/// In place of the jump from one group to the next: `rax` the next group (one more than the last), `rdx` the groups, `ecx` the key, `r8` the object.
/// `rbx`, `r11`, `r13`, `r14`, `xmm1` and the flags are free: each is written before it is read, on every way on.
#[unsafe(naked)]
unsafe extern "system" fn next_group() {
    core::arch::naked_asm!(
        "lea r11, [rax + rax*8 - 9]",
        "shl r11, 4",
        "vmovdqu xmm1, xmmword ptr [rdx + r11]",
        // (Only 0x80 stays below nought.)
        "vpsignb xmm1, xmm1, xmm1",
        "vpmovmskb r11d, xmm1",
        "test r11d, r11d",
        "jnz 2f",
        "jmp qword ptr [rip + {round}]",
        // The title calls from here as well: the stack is as a call wants it.
        "2:",
        "mov rbx, r8",
        "mov r14d, r9d",
        "mov rdx, r8",
        "call {came}",
        "test al, al",
        "jz 3f",
        "mov rdx, rbx",
        "mov r8, rbx",
        "mov r9d, r14d",
        "jmp qword ptr [rip + {again}]",
        "3:",
        "jmp qword ptr [rip + {leave}]",
        round = sym TO_ROUND, leave = sym TO_LEAVE, again = sym TO_AGAIN, came = sym came_meanwhile,
    )
}

/// Whether the entry the title just missed is there now. If not, it is counted.
#[cold]
extern "system" fn came_meanwhile(key: u32, object: usize) -> bool {
    #[cfg(test)]
    tests::meanwhile();
    let base = BASE.load(Acquire);
    // SAFETY: the map the title just went through, by the two words it reads for that.
    if unsafe { held(((base + MAP_COUNT) as *const u32).read_volatile(), ((base + MAP_GROUPS) as *const usize).read_volatile(), key) } {
        return true;
    }
    let count = ABSENT.fetch_add(1, Relaxed) + 1;
    if title_code::to_say(count) {
        tracing::warn!("the engine: object {object:#x} (key {key:#010x}) is not in the frame's map of instances: left out of one view for this frame ({count} so far)");
    }
    false
}

/// Whether the map has `key`, looked up as the title does.
///
/// # Safety
/// `groups` is nought or `count` groups that can be read.
unsafe fn held(count: u32, groups: usize, key: u32) -> bool {
    if groups == 0 || !count.is_power_of_two() {
        return false;
    }
    let hash = hash(key);
    for n in 0..count {
        let at = groups + GROUP * ((hash >> 7).wrapping_add(n) & (count - 1)) as usize;
        // SAFETY: by contract.
        let (used, entries) = unsafe { ((at as *const [u8; 16]).read_unaligned(), ((at + 16) as *const [[u32; 2]; 16]).read_unaligned()) };
        if used.iter().zip(&entries).any(|(&u, e)| u == (hash & 0x7F) as u8 && e[0] == key) {
            return true;
        }
        if used.contains(&NEVER_USED) {
            return false;
        }
    }
    false
}

/// The map's hash of a key.
fn hash(key: u32) -> u32 {
    let mut h = (key ^ key >> 16).wrapping_mul(0x85EB_CA6B);
    h = (h ^ h >> 13).wrapping_mul(0xC2B2_AE35);
    h ^ h >> 16
}

/// Whether `view_guard` would keep the search from going on for ever, and not only watch it or stay out.
fn guarded(view_finish_guard: Option<&str>) -> bool {
    matches!(view_finish_guard.map(str::trim), None | Some("" | "1" | "on" | "true"))
}

/// Gives the search its end. False: it has none, and `view_guard` is wanted as before.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn draw_search(base: usize) -> bool {
    if !super::enabled("LARP_DRAW_SEARCH") || !guarded(std::env::var("LARP_VIEW_FINISH_GUARD").ok().as_deref()) {
        return false;
    }
    // SAFETY: by contract.
    match unsafe { end_the_search(base) } {
        Ok(()) => {
            tracing::info!("the engine: the search for an instance ends where the entry cannot be (LARP_DRAW_SEARCH)");
            true
        }
        Err(why) => {
            tracing::warn!("the engine: the search for an instance: left as it is: {why}");
            false
        }
    }
}

/// # Safety
/// As [`draw_search`].
unsafe fn end_the_search(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    unsafe { title_code::compare(base, &SITES) }?;
    for (to, rva) in [(&BASE, 0), (&TO_ROUND, ROUND), (&TO_LEAVE, LEAVE.at), (&TO_AGAIN, AGAIN)] {
        to.store(base + rva, Release);
    }
    // SAFETY: a jump whose bytes were just compared, inside a function nobody runs yet. `next_group` goes on in that function, and changes only what
    // the title does not read again.
    unsafe { larp_loader::jmp_site(base + NEXT_JUMP, &NEXT_JUMP_CODE, next_group as *const () as usize) }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::sync::{Mutex, PoisonError};

    use super::super::title_code::image::Image;
    use super::*;

    /// `next_group` knows one image: one test at a time.
    static ONE: Mutex<()> = Mutex::new(());

    thread_local! {
        /// What another thread does between the title's look and the second one: writes this word to this address.
        static MEANWHILE: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
        /// What the title added to its items.
        static ADDED: RefCell<Vec<[usize; 5]>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn meanwhile() {
        if let Some((at, word)) = MEANWHILE.take() {
            // SAFETY: the test's own map.
            unsafe { (at as *mut usize).write_volatile(word) };
        }
    }

    extern "system" fn add(item: usize, word: u32, bin: u32, kind: u32, entity: u32) {
        ADDED.with_borrow_mut(|a| a.push([item, word as usize, bin as usize, kind as usize, entity as usize]));
    }

    type Search = extern "system" fn(u32, usize, usize, u16, i16, u8, u8);

    /// Where a pool's objects are is in this table.
    const POOLS: usize = 0xABB_E7C0;
    const POOL: usize = 5;
    const STRIDE: usize = 0xC0;

    /// Objects of one pool, and the frame's map with those `there`.
    struct Scene {
        objects: Vec<u8>,
        _generations: Vec<u32>,
        _pool: Box<[usize; 6]>,
        keys: Vec<u32>,
        groups: Vec<[u64; 2]>,
        count: u32,
    }

    impl Scene {
        fn new(objects: usize, there: impl Fn(usize) -> bool) -> Scene {
            let mut memory = vec![0u8; objects * STRIDE];
            memory.chunks_exact_mut(STRIDE).enumerate().for_each(|(n, o)| (o[0x30], o[0x90]) = (POOL as u8, (n * 7) as u8));
            let generations: Vec<u32> = (0..objects as u32).map(|n| ((n * 37) & 0x3FF) << 17 | n & 0x1FFFF).collect();
            let keys = (0..objects as u32).map(|n| n | (POOL as u32) << 17 | ((n * 37) & 0x3FF) << 22).collect();
            let pool = Box::new([memory.as_ptr() as usize, STRIDE, 0, 0, 0, generations.as_ptr() as usize]);
            let wanted = (0..objects).filter(|&n| there(n)).count();
            // As full as the title lets it become.
            let count = (1u32..).find(|c| c.is_power_of_two() && (c * 16 * 87 / 100) as usize >= wanted).unwrap();
            let mut scene = Scene { objects: memory, _generations: generations, _pool: pool, keys, groups: vec![[0; 2]; count as usize * 9], count };
            scene.groups.iter_mut().step_by(9).for_each(|used| *used = [u64::from_ne_bytes([NEVER_USED; 8]); 2]);
            (0..objects).filter(|&n| there(n)).for_each(|n| scene.insert(n));
            scene
        }

        fn at(&self) -> usize {
            self.groups.as_ptr() as usize
        }

        /// As title+0x554F7E0 does it.
        fn insert(&mut self, n: usize) {
            let hash = hash(self.keys[n]);
            let bytes = self.groups.as_mut_ptr().cast::<u8>();
            for group in (0..self.count).map(|g| ((hash >> 7).wrapping_add(g) & (self.count - 1)) as usize) {
                // SAFETY: inside the groups.
                unsafe {
                    let used = bytes.add(GROUP * group);
                    if let Some(place) = (0..16).find(|&p| *used.add(p) == NEVER_USED) {
                        *used.add(place) = (hash & 0x7F) as u8;
                        used.add(16 + 8 * place).cast::<[u32; 2]>().write_unaligned([self.keys[n], n as u32 ^ 0x5A5A]);
                        return;
                    }
                }
            }
            panic!("a full map");
        }

        /// Whether the entry lies behind its first group.
        fn behind(&self, n: usize) -> bool {
            let group = GROUP * (hash(self.keys[n]) >> 7 & (self.count - 1)) as usize;
            // SAFETY: inside the groups.
            !unsafe { std::slice::from_raw_parts((self.at() + group + 16) as *const [u32; 2], 16) }.iter().any(|e| e[0] == self.keys[n])
        }

        fn object(&self, n: usize) -> usize {
            self.objects.as_ptr() as usize + n * STRIDE
        }

        fn put_into(&self, base: usize) {
            // SAFETY: the words of the test's own image.
            unsafe {
                ((base + POOLS + 8 * POOL) as *mut usize).write(self._pool.as_ptr() as usize);
                ((base + MAP_COUNT) as *mut u32).write(self.count);
                ((base + MAP_GROUPS) as *mut usize).write(self.at());
            }
        }
    }

    fn search(base: usize) -> Search {
        // SAFETY: the title's function, or what the test made of it.
        unsafe { std::mem::transmute::<usize, Search>(base + SEARCH.at) }
    }

    #[test]
    fn the_break_of_slow_frames_becomes_the_way_out() {
        let image = Image::new(&[&SLOW]);
        // SAFETY: the test's own image.
        unsafe { go_on_when_slow(image.base) }.unwrap();
        let mut expected = SLOW.bytes.to_vec();
        expected[SLOW_BREAK - SLOW.at] = 0x90;
        assert_eq!(image.read(SLOW.at, expected.len()), expected);
        // Both ways to it lead through it to the function's end.
        let short = |at: usize| (SLOW.at + at + 2).wrapping_add_signed(isize::from(expected[at + 1] as i8));
        assert_eq!((short(2), short(7), short(10)), (SLOW_BREAK, 0x227_9D41, 0x227_9D41));
        Image::new(&[&SLOW]).refuses_other_code(&[&SLOW], go_on_when_slow);
    }

    #[test]
    fn only_the_guard_itself_is_replaced() {
        for value in [None, Some(""), Some(" 1 "), Some("on"), Some("true")] {
            assert!(guarded(value), "{value:?}");
        }
        for value in ["0", "off", "false", "report", "2"] {
            assert!(!guarded(Some(value)), "{value}");
        }
    }

    #[test]
    fn another_builds_search_is_left_as_it_is() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        Image::new(&SITES).refuses_other_code(&SITES, end_the_search);
    }

    /// The title's search on its own: what follows a match writes the group and the place to the item, and leaves.
    #[test]
    fn a_search_finds_what_is_there_and_ends_where_nothing_is() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let image = Image::new(&SITES);
        for at in [POOLS, MAP_COUNT] {
            image.write(at, &[0; 0x40]);
        }
        // mov [rsi], eax; mov [rsi+4], r11d; mov [rsi+8], r9d; jmp LEAVE
        let mut found = vec![0x89, 0x06, 0x44, 0x89, 0x5E, 0x04, 0x44, 0x89, 0x4E, 0x08, 0xE9];
        let from = SEARCH.at + SEARCH.bytes.len();
        found.extend(((LEAVE.at - from - found.len() - 4) as i32).to_le_bytes());
        image.write(from, &found);
        // SAFETY: the test's own image, which nothing runs yet.
        unsafe { end_the_search(image.base) }.unwrap();
        let before = ABSENT.load(Relaxed);
        let mut absent = 0;
        // (3,564 of 4,096 places: as full as it gets.)
        let mut scene = Scene::new(4000, |n| n < 3563);
        scene.put_into(image.base);
        assert!((0..3563).filter(|&n| scene.behind(n)).count() > 100, "searches that go on");
        let find = |object: usize| {
            let mut item = [u32::MAX; 4];
            search(image.base)(7, object, item.as_mut_ptr() as usize, 0x4321, 0, 0, 0);
            item
        };
        for n in 0..4000 {
            let [group, place, mask, _] = find(scene.object(n));
            if n < 3563 {
                let entry = scene.at() + GROUP * group as usize + 16 + 8 * place as usize;
                // SAFETY: inside the groups.
                assert_eq!((unsafe { *(entry as *const u32) }, mask & 0xFFFF), (scene.keys[n], 0x4321), "object {n}");
            } else {
                assert_eq!([group, place, mask], [u32::MAX; 3], "object {n}");
                absent += 1;
            }
        }
        // No object at all: its key is not in the map either.
        assert_eq!(find(0), [u32::MAX; 4]);
        absent += 1;
        assert_eq!(ABSENT.load(Relaxed) - before, absent);

        // One that comes between the two looks is found: the map is another by then.
        let without = scene.groups.clone();
        scene.insert(3999);
        // SAFETY: the word of the test's own image.
        unsafe { ((image.base + MAP_GROUPS) as *mut usize).write(without.as_ptr() as usize) };
        MEANWHILE.set(Some((image.base + MAP_GROUPS, scene.at())));
        let [group, place, mask, _] = find(scene.object(3999));
        let entry = scene.at() + GROUP * group as usize + 16 + 8 * place as usize;
        // SAFETY: inside the groups.
        assert_eq!((unsafe { *(entry as *const u32) }, mask & 0xFFFF), (scene.keys[3999], 0x4321));
        assert_eq!((MEANWHILE.take(), ABSENT.load(Relaxed) - before), (None, absent));
    }

    /// The title's whole function, with what adds to an item replaced: [`add`].
    fn whole(change: impl FnOnce(usize)) -> usize {
        const ADD: usize = 0x50E_BAD0;
        let base = super::super::program_tests::lay_out().base;
        // SAFETY: the test's own copy of the program, which nothing runs yet.
        unsafe {
            let entry = std::slice::from_raw_parts((base + ADD) as *const u8, 8).to_vec();
            larp_loader::replace(base + ADD, &entry, add as *const () as usize).unwrap();
        }
        change(base);
        base
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn retail_draws_the_same_and_goes_on_when_slow() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let own = whole(|_| ());
        // SAFETY: as in `whole`.
        let ours = whole(|base| unsafe {
            go_on_when_slow(base).unwrap();
            end_the_search(base).unwrap();
        });
        let there = |n: usize| n % 9 != 4;
        let scene = Scene::new(8000, there);
        [own, ours].into_iter().for_each(|base| scene.put_into(base));
        let mut item = [0usize; 32];
        // (Something to add to in every bin; the word at 0xA0 says which bins are asked for.)
        item[5..20].fill(1);
        let before = ABSENT.load(Relaxed);
        let mut added = 0;
        for n in 0..8000 {
            item[20] = [0, 0x1_0000, 0x2_0000, 0x4_0000][n % 4];
            let bit = 1u16 << (4 + n % 8);
            let mask = if n % 3 == 0 { bit | 0x8000 } else { bit };
            let ask = |base: usize| {
                ADDED.take();
                let shade = if n % 5 == 0 { (n % 256) as i16 } else { -1 };
                search(base)(n as u32, scene.object(n), item.as_ptr() as usize, mask, shade, (n % 2) as u8, (n % 16) as u8);
                ADDED.take()
            };
            let ours = ask(ours);
            // (The title's own never comes back from one that is not there.)
            let own = if there(n) { ask(own) } else { Vec::new() };
            assert_eq!(ours, own, "object {n}");
            added += own.len();
        }
        assert!(added > 5000, "{added}");
        assert_eq!(ABSENT.load(Relaxed) - before, (0..8000).filter(|&n| !there(n)).count() as u64);
    }

    /// What one search takes as the title has it, with `view_guard`'s own search before it, and with the end in it.
    #[test]
    #[ignore = "a measurement, and needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn retail_what_a_search_takes() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let images = [
            whole(|_| ()),
            // SAFETY: as in `whole`.
            whole(|base| unsafe { super::super::view_guard::install(crate::title::BUILD, base) }),
            // SAFETY: as above.
            whole(|base| unsafe { end_the_search(base) }.unwrap()),
        ];
        for objects in [2_000usize, 20_000, 100_000] {
            let scene = Scene::new(objects, |_| true);
            images.into_iter().for_each(|base| scene.put_into(base));
            // The item has nothing to add to: the function leaves right behind its search.
            let item = [0usize; 32];
            let order: Vec<usize> = (0..objects).map(|n| scene.object((n * 7919) % objects)).collect();
            let mut took = [const { Vec::new() }; 3];
            for round in 0..61 {
                for turn in 0..3 {
                    let which = (round + turn) % 3;
                    let search = search(images[which]);
                    let start = std::time::Instant::now();
                    order.iter().for_each(|&object| search(1, object, item.as_ptr() as usize, 0x8001, -1, 0, 0));
                    took[which].push(start.elapsed().as_nanos() as f64 / objects as f64);
                }
            }
            let [own, guard, ours] = took.map(|mut t: Vec<f64>| {
                t.sort_by(f64::total_cmp);
                t[t.len() / 2]
            });
            let behind = (0..objects).filter(|&n| scene.behind(n)).count();
            println!("{objects} objects ({behind} behind their first group): the title's {own:.1} ns, with the guard {guard:.1} ns, with the end {ours:.1} ns");
        }
    }
}
