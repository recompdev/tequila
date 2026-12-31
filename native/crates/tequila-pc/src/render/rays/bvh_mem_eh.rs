//! Two things the engine does with structures for rays by itself, done here instead (`LARP_PC_BVH_MEM_EH`; `docs/PC_RENDER.md`, "Structures for rays").
//!
//! After EngineHook `dfd0ad8` (GPL-3.0-or-later), `create/bvh-memory`:
//!
//! * **Pieces of its stretch** (`structure_alloc`, `node_free`). The engine deals memory for structures of its own out of one long stretch, and memory of
//!   the card stands behind each block a piece lies in. While a place loads it has some 100 MiB of pieces there, soon after 10 to 50, and those are left all
//!   over the blocks that were filled once: nobody else may lie between them. So a piece is taken from among all other structures
//!   ([`Rays::instead_of_piece`]), which fill such gaps, and what is freed there rests until no list can use it. The engine's own accounts of the stretch
//!   stay: how much it plans with is a sum over its entries and not what the stretch says. (It also asks how long the longest free piece is, and hears "all
//!   of it".)
//! * **Its lists of instances** (`instance_rows`). For each instance the engine calls two functions, writes sixteen words one by one and reads them back by
//!   the half. [`write_rows`] stands in place of that loop and writes the same bytes.
//!
//! Not taken over: its hold of a freed structure until every list of instances that may name it was built anew (here instances of what is gone are struck out
//! before each build, and memory rests for [`FRAMES`](super::super::field::FRAMES)), and its checks of sizes, which `structures.rs` has.
use std::arch::x86_64::{
    _mm_loadu_ps, _mm_movehl_ps, _mm_movelh_ps, _mm_set_epi64x, _mm_storeu_ps, _mm_storeu_si128, _mm_unpackhi_ps, _mm_unpacklo_ps,
};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use super::{Rays, Taken};

/// `LARP_PC_BVH_MEM_EH=0`: the engine deals out its stretch and writes its lists of instances by itself.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::super::dlss_inputs::says("LARP_PC_BVH_MEM_EH"))
}

impl Rays {
    /// Memory in place of a piece of the engine's stretch: its address. `None`: the engine is to deal one out as ever (also if there is no room here). It is
    /// given back like any other structure's, and with the stretch at the latest.
    pub(crate) fn instead_of_piece(&self, bytes: u64) -> Option<u64> {
        if on() { self.among_others(bytes) } else { None }
    }

    fn among_others(&self, bytes: u64) -> Option<u64> {
        // (The engine's own function has nothing for nothing.)
        if bytes == 0 {
            return None;
        }
        let stretch = self.dealt.lock().unwrap_or_else(|e| e.into_inner()).last()?.0;
        let at = self.structures.take(bytes).ok()?;
        self.counts.taken.fetch_add(1, Relaxed);
        self.notes("taken for a piece", at, bytes);
        self.taken().insert(at, Taken { len: bytes, instead: Some(stretch), ..Default::default() });
        Some(self.structures.va + at)
    }
}

/// An instance as the engine has it: four columns of four floats, its number and mask, a word of three parts (the hit group's place in 24 bits, the
/// structures it goes into in 35, the engine's flags in 5), and the address of what it is one of.
#[repr(C)]
#[derive(Clone, Copy)]
struct Source {
    columns: [[f32; 4]; 4],
    number: u32,
    _unused: u32,
    word: u64,
    address: u64,
    _rest: u64,
}

/// What the engine asks for: which instances, how many (in 26 bits), and for which structures (in 35).
#[repr(C)]
struct Request {
    sources: *const Source,
    _to: u64,
    count: u32,
    _flags: u32,
    structures: u64,
}

const _: () = assert!(size_of::<Source>() == 0x60 && std::mem::offset_of!(Source, word) == 0x48 && std::mem::offset_of!(Source, address) == 0x50);
const _: () = assert!(std::mem::offset_of!(Request, count) == 0x10 && std::mem::offset_of!(Request, structures) == 0x18);

const COUNT: u32 = (1 << 26) - 1;
const PLACE: u32 = (1 << 24) - 1;
const STRUCTURES: u64 = (1 << 35) - 1;

/// The API's flags for each value of the engine's five bits, where they stand in their word. ([`install`] asks the function that knows them.)
static FLAGS: [AtomicU32; 32] = [const { AtomicU32::new(0) }; 32];

/// The engine's loop: a description (`D3D12_RAYTRACING_INSTANCE_DESC`) of every instance that goes into the structure asked for, one behind the other. How many
/// there are.
///
/// # Safety
/// The engine's request, its instances, and room for a description of each.
unsafe extern "system" fn write_rows(request: *const Request, to: *mut f32) -> u32 {
    // SAFETY: the caller's; nothing of it is promised to be aligned.
    unsafe {
        let Request { sources, count, structures, .. } = request.read_unaligned();
        let mut written = 0;
        for i in 0..(count & COUNT) as usize {
            let source = sources.add(i);
            let word = (&raw const (*source).word).read_unaligned();
            if word >> 24 & structures & STRUCTURES == 0 {
                continue;
            }
            // Bits are moved here and never computed with: a "not a number" comes out as it went in.
            let from: *const f32 = (&raw const (*source).columns).cast();
            let [x, y, z, w] = [0, 4, 8, 12].map(|n| _mm_loadu_ps(from.add(n)));
            let (xy, zw) = (_mm_unpacklo_ps(x, y), _mm_unpacklo_ps(z, w));
            let last = _mm_movelh_ps(_mm_unpackhi_ps(x, y), _mm_unpackhi_ps(z, w));
            let number = (&raw const (*source).number).read_unaligned();
            let address = (&raw const (*source).address).read_unaligned();
            let place = word as u32 & PLACE | FLAGS[(word >> 59) as usize].load(Relaxed);
            let row = to.add(16 * written as usize);
            _mm_storeu_ps(row, _mm_movelh_ps(xy, zw));
            _mm_storeu_ps(row.add(4), _mm_movehl_ps(zw, xy));
            _mm_storeu_ps(row.add(8), last);
            _mm_storeu_si128(row.add(12).cast(), _mm_set_epi64x(address as i64, (u64::from(place) << 32 | u64::from(number)) as i64));
            written += 1;
        }
        written
    }
}

/// The engine's loop (the request in `rsi`, where the descriptions go in `r12`, how many in `ebx`), and what comes behind it. That reads none of the other
/// registers the loop uses.
const LOOP: usize = 0x7_5802;
const BEHIND: usize = 0x7_58DB;
#[rustfmt::skip]
const CODE: [u8; 179] = [
    0x45, 0x31, 0xED, 0x31, 0xED, 0x31, 0xDB, 0xC5, 0xF8, 0x57, 0xC0, 0xC5, 0xFC, 0x11, 0x44, 0x24, 0x40, 0xC5, 0xFC, 0x11, 0x44, 0x24, 0x30,
    0x4C, 0x8B, 0x36, 0x4F, 0x8B, 0x7C, 0x2E, 0x48, 0x4C, 0x89, 0xF9, 0x48, 0xC1, 0xE9, 0x18, 0x48, 0x23, 0x4E, 0x18, 0x48, 0xC1, 0xE1, 0x1D,
    0x74, 0x69, 0x4B, 0x8D, 0x14, 0x2E, 0x48, 0x8D, 0x4C, 0x24, 0x30, 0xC5, 0xF8, 0x77, 0xE8, 0xED, 0x75, 0x53, 0x05, 0x43, 0x8B, 0x44, 0x2E,
    0x40, 0x44, 0x89, 0xFF, 0x49, 0xC1, 0xEF, 0x3B, 0x44, 0x89, 0xF9, 0x81, 0xE7, 0xFF, 0xFF, 0xFF, 0x00, 0x89, 0x44, 0x24, 0x60, 0xE8, 0x4F,
    0x76, 0x53, 0x05, 0x0F, 0xB6, 0xC0, 0xC1, 0xE0, 0x18, 0x09, 0xF8, 0x89, 0x44, 0x24, 0x64, 0x4B, 0x8B, 0x44, 0x2E, 0x50, 0x48, 0x89, 0x44,
    0x24, 0x68, 0x89, 0xD8, 0xFF, 0xC3, 0xC5, 0xFC, 0x10, 0x44, 0x24, 0x30, 0x48, 0xC1, 0xE0, 0x06, 0xC4, 0xC1, 0x7C, 0x11, 0x04, 0x04, 0xC5,
    0xFC, 0x10, 0x44, 0x24, 0x50, 0xC4, 0xC1, 0x7C, 0x11, 0x44, 0x04, 0x20, 0x8B, 0x46, 0x10, 0x89, 0xC1, 0x48, 0xFF, 0xC5, 0x49, 0x83, 0xC5,
    0x60, 0x81, 0xE1, 0xFF, 0xFF, 0xFF, 0x03, 0x48, 0x39, 0xCD, 0x0F, 0x82, 0x56, 0xFF, 0xFF, 0xFF, 0xEB, 0x26,
];
/// Bytes of the loop that ours is called from; the rest of it never runs then.
const OVER: usize = 23;
/// Where the call is in them, before it is aimed.
const CALL: usize = 6;
const AIMLESS: [u8; 5] = [0xE8, 0, 0, 0, 0];

/// Puts [`write_rows`] in place of the engine's loop. `flags`: what the engine's own flags of an instance are for the API. Other code there stays as it is.
///
/// # Safety
/// The program is mapped at `base` and does not run yet.
pub(in crate::render) unsafe fn install(base: usize, flags: extern "system" fn(u32) -> u64) {
    if !on() {
        return;
    }
    // SAFETY: the caller's.
    match unsafe { over_the_loop(base, flags) } {
        Ok(()) => tracing::debug!("PC renderer: lists of instances are written here"),
        Err(why) => tracing::warn!("PC renderer: the engine goes on writing its lists of instances by itself: {why}"),
    }
}

unsafe fn over_the_loop(base: usize, flags: extern "system" fn(u32) -> u64) -> Result<(), String> {
    let at = base + LOOP;
    // SAFETY: the caller's.
    if unsafe { std::slice::from_raw_parts(at as *const u8, CODE.len()) } != CODE {
        return Err(format!("other code at +{LOOP:#x}"));
    }
    for (of, to) in FLAGS.iter().enumerate() {
        to.store((flags(of as u32) as u32) << 24, Relaxed);
    }
    let mut new = [0xCC; OVER];
    // mov rcx, rsi; mov rdx, r12; call ours; mov ebx, eax; jmp behind the loop
    new[..CALL].copy_from_slice(&[0x48, 0x89, 0xF1, 0x4C, 0x89, 0xE2]);
    new[CALL..CALL + 5].copy_from_slice(&AIMLESS);
    new[CALL + 5..CALL + 8].copy_from_slice(&[0x89, 0xC3, 0xE9]);
    new[CALL + 8..CALL + 12].copy_from_slice(&((BEHIND - LOOP - CALL - 12) as u32).to_le_bytes());
    // SAFETY: whole instructions of code that was just compared and that nothing runs yet. Nobody jumps to one of them but the loop's own end.
    unsafe {
        larp_loader::patch(at, &CODE[..OVER], &new).map_err(|e| format!("the loop: {e}"))?;
        larp_loader::call_site(at + CALL, &AIMLESS, write_rows as *const () as usize).map_err(|e| {
            let back = larp_loader::patch(at, &new, &CODE[..OVER]);
            format!("the call: {e}{}", if back.is_err() { ", and its bytes are not back" } else { "" })
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

    use super::super::super::field::FRAMES;
    use super::super::super::mapper::Mapper;
    use super::super::super::testgpu::Gpu;
    use super::*;

    /// The functions the loop calls: one moves a matrix's columns into rows, one knows the flags.
    const TURN: usize = 0x55A_CE30;
    const KNOWS_FLAGS: usize = 0x55A_CEB0;
    const THUNK: usize = 0x100;
    const MIB: u64 = 1 << 20;

    fn rays() -> Option<(Gpu, Rays)> {
        let gpu = Gpu::get()?;
        let rays = Rays::new(&gpu.device, &Mapper::new(&gpu.device).unwrap()).expect("structures for rays");
        Some((gpu, rays))
    }

    /// Numbers that look like chance and are the same every time.
    fn chance(seed: &mut u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        *seed
    }

    fn put(at: usize, bytes: &[u8]) {
        // SAFETY: the callers': executable memory of the test's, of which nothing runs meanwhile.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    }

    /// `jmp [rip]`, and to where.
    fn jump(to: usize) -> Vec<u8> {
        [&[0xFF, 0x25, 0, 0, 0, 0][..], &to.to_le_bytes()].concat()
    }

    type Loop = unsafe extern "system" fn(*const Request, *mut f32) -> u32;

    /// The loop at `base` as a function: what the engine's own has around it is a frame, the request in `rsi`, where the rows go in `r12`, and how many
    /// instances there are in `eax` (it is read again only behind the first one that is written).
    fn callable(base: usize) -> Loop {
        // push rbx, rbp, rsi, rdi, r12 to r15; sub rsp, 0xC8; mov rsi, rcx; mov r12, rdx; mov eax, [rsi + 16]; jmp the loop
        let mut before = vec![0x53, 0x55, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x81, 0xEC, 0xC8, 0, 0, 0];
        before.extend([0x48, 0x89, 0xCE, 0x49, 0x89, 0xD4, 0x8B, 0x46, 0x10, 0xE9]);
        before.extend(((LOOP - THUNK - before.len() - 4) as u32).to_le_bytes());
        put(base + THUNK, &before);
        // mov eax, ebx; vzeroupper; and back
        put(base + BEHIND, &[0x89, 0xD8, 0xC5, 0xF8, 0x77, 0x48, 0x81, 0xC4, 0xC8, 0, 0, 0, 0x41, 0x5F, 0x41, 0x5E, 0x41, 0x5D, 0x41, 0x5C, 0x5F, 0x5E, 0x5D, 0x5B, 0xC3]);
        // SAFETY: the function just written, which keeps the registers it has to.
        unsafe { std::mem::transmute(base + THUNK) }
    }

    extern "system" fn turn(to: *mut [u32; 12], columns: *const [u32; 16]) {
        // SAFETY: the loop's own room, and its instance.
        unsafe { to.write_unaligned(std::array::from_fn(|i| columns.read_unaligned()[i % 4 * 4 + i / 4])) };
    }

    /// What `hooks_rays.rs` has for them, as the API's numbers say it: the triangles' back too, which side is the front, all opaque, nothing opaque.
    extern "system" fn api_flags(of: u32) -> u64 {
        let side = if of & 4 != 0 { 1 } else { u64::from(of >> 2 & 2) };
        side | if of & 1 != 0 { 4 } else { u64::from(of << 2 & 8) }
    }

    /// The engine's loop alone, in an image of the test's, with ours for the two functions it calls.
    fn image() -> usize {
        // SAFETY: a reservation of the test's own, and pages of it.
        unsafe {
            let base = VirtualAlloc(std::ptr::null(), 0x55B_0000, MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            assert_ne!(base, 0);
            for (at, bytes) in [(0, 0x1000), (LOOP, 0x200), (TURN, 0x200)] {
                assert!(!VirtualAlloc((base + at) as *const _, bytes, MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            }
            put(base + LOOP, &CODE);
            put(base + TURN, &jump(turn as *const () as usize));
            put(base + KNOWS_FLAGS, &jump(api_flags as *const () as usize));
            base
        }
    }

    /// Instances of any bits, `share` of a hundred of them for the structure `1`.
    fn instances(count: usize, share: u64, seed: &mut u64) -> Vec<Source> {
        let one = |_| {
            let columns = std::array::from_fn(|_| std::array::from_fn(|_| f32::from_bits(chance(seed) as u32)));
            let goes = if chance(seed) % 100 < share { 1 } else { chance(seed) << 1 & STRUCTURES };
            Source {
                columns,
                number: chance(seed) as u32,
                _unused: chance(seed) as u32,
                word: chance(seed) & u64::from(PLACE) | goes << 24 | chance(seed) << 59,
                address: chance(seed),
                _rest: chance(seed),
            }
        };
        (0..count).map(one).collect()
    }

    fn request(of: &[Source], structures: u64) -> Request {
        Request { sources: of.as_ptr(), _to: 0, count: 0x1400_0000 | of.len() as u32, _flags: 0, structures }
    }

    /// The engine's own code writes the same bytes as ours, before and after ours is put in its place.
    #[test]
    fn our_rows_are_those_of_the_engines_loop() {
        let base = image();
        let engine = callable(base);
        let mut seed = 0x9E37_79B9_7F4A_7C15;
        let mut cases = Vec::new();
        let mut rows = 0;
        for turn in 0..300 {
            let of = instances(chance(&mut seed) as usize % 70 + 1, 40, &mut seed);
            // One, all, the last of the 35, the first behind them, none.
            let structures = [1, u64::MAX, 1 << 34, 1 << 35, 0][turn % 5];
            // (Nothing promises that they are aligned for vectors; what lies behind the last row is not touched.)
            let mut to = vec![0xA5A5_A5A5u32; 16 * of.len() + 17];
            // SAFETY: a request of the test's with room for all its rows.
            let count = unsafe { engine(&request(&of, structures), to[1..].as_mut_ptr().cast()) };
            assert!(to[1 + 16 * count as usize..].iter().all(|&w| w == 0xA5A5_A5A5));
            rows += count;
            cases.push((of, structures, count, to));
        }
        assert!(rows > 3000, "{rows}");
        // SAFETY: the test's image, in which nothing runs now.
        unsafe { over_the_loop(base, api_flags) }.unwrap();
        // (The rest of the loop does not run any more.)
        put(base + LOOP + OVER, &[0xCC; CODE.len() - OVER]);
        for (of, structures, count, want) in cases {
            let mut to = vec![0xA5A5_A5A5u32; want.len()];
            // SAFETY: as above.
            assert_eq!(unsafe { engine(&request(&of, structures), to[1..].as_mut_ptr().cast()) }, count);
            assert!(to == want);
        }
    }

    #[test]
    fn other_code_in_the_loops_place_stays_as_it_is() {
        let base = image();
        for at in [0, OVER - 1, OVER, CODE.len() - 1] {
            let mut other = CODE;
            other[at] ^= 1;
            put(base + LOOP, &other);
            // SAFETY: the test's image, in which nothing runs.
            unsafe {
                assert!(over_the_loop(base, api_flags).is_err());
                install(base, api_flags);
                assert_eq!(std::slice::from_raw_parts((base + LOOP) as *const u8, CODE.len()), other);
            }
        }
    }

    #[test]
    fn a_structure_in_place_of_a_piece_is_given_back_by_itself_or_with_the_stretch() {
        let Some((gpu, r)) = rays() else { return };
        let before = r.structures.bytes();
        assert_eq!(r.among_others(1000), None, "the engine has no stretch of ours");
        let stretch = r.take_stretch(64 * MIB).unwrap();
        assert_eq!(r.among_others(0), None);
        let [a, b, c] = [1000, 3 * MIB, 256].map(|bytes| r.among_others(bytes).unwrap());
        for (at, bytes) in [(a, 1000), (b, 3 * MIB), (c, 256)] {
            assert!(r.holds(at) && !(stretch..stretch + 64 * MIB).contains(&at) && at % super::super::ALIGN == 0);
            assert_eq!(r.at(at), Some((bytes, None)));
        }
        assert!(r.line().ends_with("; 3 MiB among all others in place of pieces"), "{}", r.line());
        assert!(r.given_back(a, "test"), "the engine's own function must not hear of it");
        assert!(r.at(a).is_none());
        // Lists that were recorded may still read it.
        (1..FRAMES).for_each(|_| r.frame());
        assert_ne!(r.among_others(1000), Some(a));
        r.frame();
        assert_eq!(r.among_others(1000), Some(a));
        // A stretch goes with all that stands for its pieces, and with nothing else.
        let other = r.take(4096).unwrap();
        assert!(r.given_back(stretch, "test"));
        assert!([a, b, c].iter().all(|&at| r.at(at).is_none()) && r.at(other).is_some());
        assert_eq!(r.among_others(1000), None);
        let next = r.take_stretch(32 * MIB).unwrap();
        let d = r.among_others(512).unwrap();
        assert!(r.given_back(next, "test") && r.at(d).is_none() && r.given_back(other, "test"));
        (0..=FRAMES).for_each(|_| r.frame());
        assert_eq!(r.structures.bytes().0, before.0);
        assert_eq!(r.counts.taken.load(Relaxed), r.counts.given_back.load(Relaxed));
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// What is left of a stretch that was full once keeps all of its blocks; among the others it does not keep them from anybody.
    #[test]
    fn others_lie_between_what_is_left_of_the_pieces() {
        let Some((gpu, _)) = rays() else { return };
        const BYTES: u64 = 256 << 10;
        let memory = [false, true].map(|instead| {
            let r = Rays::new(&gpu.device, &Mapper::new(&gpu.device).unwrap()).unwrap();
            let stretch = r.take_stretch(64 * MIB).unwrap();
            let piece = |i: u64| {
                if instead {
                    return r.among_others(BYTES).unwrap();
                }
                assert!(r.piece(stretch + i * BYTES, BYTES));
                stretch + i * BYTES
            };
            let pieces: Vec<_> = (0..128).map(piece).collect();
            // One in each block stays.
            pieces.iter().enumerate().filter(|(i, _)| i % 8 != 0).for_each(|(_, &at)| assert_eq!(r.given_back(at, "test"), instead));
            (0..=FRAMES).for_each(|_| r.frame());
            (0..112).for_each(|_| assert!(r.take(BYTES).is_some()));
            r.structures.bytes().1 / MIB
        });
        println!("4 MiB of 32 MiB of pieces are left, and 28 MiB of others come: {memory:?} MiB of memory");
        // (Its pieces do not begin where blocks do, so they lie in 17; one more has the empty structure.)
        assert_eq!(memory[1], 36);
        assert!(memory[0] >= memory[1] + 24, "{memory:?}");
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The core of the engine's stretch, from its program: what makes one (its books, how long, places in them, their memory), deals out and takes back.
    struct Engine {
        _books: Box<([u64; 32], Vec<u128>)>,
        at: usize,
        deals: unsafe extern "system" fn(usize, u64, u64) -> u64,
        takes_back: unsafe extern "system" fn(usize, u64),
    }

    impl Engine {
        fn new(base: usize, bytes: u64) -> Engine {
            unsafe extern "C" {
                fn memset(to: *mut std::ffi::c_void, with: i32, bytes: usize) -> *mut std::ffi::c_void;
            }
            const PLACES: u32 = 0x4000;
            let mut books = Box::new(([0u64; 32], vec![0u128; 0x5_1000 / 16 + 1]));
            let at = books.0.as_mut_ptr() as usize;
            // SAFETY: the program laid out for the test. These functions of it need nothing of the program but this import, and get what they expect.
            unsafe {
                ((base + 0x679_4368) as *mut usize).write_unaligned(memset as *const () as usize);
                let makes: unsafe extern "system" fn(usize, u64, u32, *mut u128) = std::mem::transmute(base + 0x554_F680);
                makes(at, bytes, PLACES, books.1.as_mut_ptr());
                Engine { _books: books, at, deals: std::mem::transmute(base + 0x10C_A6D0), takes_back: std::mem::transmute(base + 0x53E_A050) }
            }
        }
        fn piece(&self, bytes: u64) -> u64 {
            // SAFETY: as above.
            unsafe { (self.deals)(self.at, bytes, super::super::ALIGN) }
        }
    }

    enum Happens {
        Piece(usize, u64),
        Other(usize, u64),
        Goes(usize),
        Frame,
    }

    /// Something like a run, by the counters of VIrage's `static30` and `city60`: 100 MiB of pieces while it loads, most of them gone soon after. Then
    /// (`drives`) 7 of the engine's own structures and 2 or 3 of the files' come in each frame, or next to none. Nearly half of its own are made smaller
    /// after three frames.
    fn run(drives: bool, bytes: u64) -> Vec<Happens> {
        let mut seed = 0x2545_F491_4F6C_DD1D;
        let mut all = Vec::new();
        let mut names = 0;
        let mut later: std::collections::BTreeMap<u32, Vec<(bool, usize, u64)>> = Default::default();
        let mut live = 0u64;
        let mut sizes = std::collections::HashMap::new();
        for frame in 0..3000u32 {
            for (smaller, name, bytes) in later.remove(&frame).unwrap_or_default() {
                if smaller {
                    let goes = frame + 3 + (chance(&mut seed) % 200) as u32;
                    names += 1;
                    all.push(Happens::Piece(names, bytes));
                    sizes.insert(names, bytes);
                    live += bytes;
                    later.entry(goes).or_default().push((false, names, 0));
                    later.entry(frame + 2).or_default().push((false, name, 0));
                } else {
                    all.push(Happens::Goes(name));
                    live -= sizes.remove(&name).unwrap_or(0);
                }
            }
            let mut size = |mean: u64| {
                // Many are small and a few are big.
                let normal = (0..12).map(|_| (chance(&mut seed) >> 11) as f64 / (1u64 << 53) as f64).sum::<f64>() - 6.0;
                (((1.1 * normal).exp() * mean as f64 / 1.83) as u64).max(1024).next_multiple_of(256)
            };
            let loads = frame < 200;
            let mut own = Vec::new();
            if loads && frame < 120 {
                let mut there = live;
                while there < (2 * u64::from(frame)).min(100) * MIB {
                    own.push(size(bytes));
                    there += own[own.len() - 1];
                }
            } else if !loads {
                own.extend((0..if drives { 7 } else { u32::from(frame % 2 == 0) }).map(|_| size(bytes)));
            }
            let others: Vec<_> = (0..if loads { 6 } else if drives { 2 + frame % 2 } else { u32::from(frame % 20 == 0) }).map(|_| size(190 << 10)).collect();
            for bytes in own {
                names += 1;
                all.push(Happens::Piece(names, bytes));
                sizes.insert(names, bytes);
                live += bytes;
                if chance(&mut seed) % 100 < 45 {
                    later.entry(frame + 3).or_default().push((true, names, (bytes / 2).next_multiple_of(256)));
                } else if !(loads && chance(&mut seed) % 100 < 12) {
                    let goes = if loads { 160 + chance(&mut seed) % 60 } else { u64::from(frame) + 3 + chance(&mut seed) % 180 };
                    later.entry((goes as u32).max(frame + 1)).or_default().push((false, names, 0));
                }
            }
            for bytes in others {
                names += 1;
                all.push(Happens::Other(names, bytes));
                if !loads || drives && chance(&mut seed) % 100 < 80 {
                    later.entry(frame + 1 + (chance(&mut seed) % 840) as u32).or_default().push((false, names, 0));
                }
            }
            all.push(Happens::Frame);
        }
        all
    }

    /// `TEQUILA_TEST_PROGRAM=<the game's exe>`: the memory behind the same structures when the engine's own code deals its stretch out, and among all others.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn memory_behind_the_engines_stretch_and_among_all_others() {
        let Some((gpu, _)) = rays() else { return };
        let base = crate::engine::program_tests::lay_out().base;
        for (drives, bytes) in [(false, 43 << 10), (false, 120 << 10), (true, 43 << 10), (true, 120 << 10)] {
            let events = run(drives, bytes);
            let [own, ours] = [false, true].map(|instead| {
                let r = Rays::new(&gpu.device, &Mapper::new(&gpu.device).unwrap()).unwrap();
                let engine = Engine::new(base, 700 * MIB);
                let stretch = r.take_stretch(700 * MIB).unwrap();
                let mut places = std::collections::HashMap::new();
                let (mut frame, mut sum, mut most, mut looks) = (0, 0, 0, 0);
                for event in &events {
                    match *event {
                        Happens::Piece(name, bytes) => {
                            let at = if instead {
                                r.among_others(bytes).unwrap()
                            } else {
                                let at = stretch + engine.piece(bytes);
                                assert!(r.piece(at, bytes));
                                at
                            };
                            assert!(places.insert(name, at).is_none());
                        }
                        Happens::Other(name, bytes) => {
                            places.insert(name, r.take(bytes).unwrap());
                        }
                        Happens::Goes(name) => {
                            let at = places.remove(&name).unwrap();
                            if !r.given_back(at, "test") {
                                // SAFETY: a piece of the engine's stretch, by its own code.
                                unsafe { (engine.takes_back)(engine.at, at - stretch) };
                            }
                        }
                        Happens::Frame => {
                            r.frame();
                            frame += 1;
                            if frame > 1000 && frame % 50 == 0 {
                                let there = r.structures.bytes().1 / MIB;
                                (sum, most, looks) = (sum + there, most.max(there), looks + 1);
                            }
                        }
                    }
                }
                (sum / looks, most)
            });
            println!("{}, {} KiB a piece: (MiB, at most) by the engine {own:?}, among all others {ours:?}", if drives { "drives" } else { "stands" }, bytes >> 10);
            assert!(ours.0 <= own.0, "{ours:?} {own:?}");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    /// The same way: the time of the engine's loop as it runs without ours (its flags come from a function of ours already), and with it. It says something only as
    /// the program itself is built, without the checks of a test: `CARGO_PROFILE_TEST_OPT_LEVEL=3`, `CARGO_PROFILE_TEST_DEBUG_ASSERTIONS=false`.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn time_of_the_engines_loop_and_of_ours() {
        let loops = [false, true].map(|instead| {
            let base = crate::engine::program_tests::lay_out().base;
            put(base + KNOWS_FLAGS, &jump(api_flags as *const () as usize));
            let whole = callable(base);
            if instead {
                // SAFETY: a program laid out for the test, of which nothing runs.
                unsafe { over_the_loop(base, api_flags) }.unwrap();
            }
            whole
        });
        let mut seed = 0x9E37_79B9_7F4A_7C15;
        for (count, share) in [(1140, 100), (1600, 70), (6000, 20)] {
            let of = instances(count, share, &mut seed);
            let asked = request(&of, 1);
            let mut to = vec![0f32; 16 * count];
            let mut samples = [Vec::new(), Vec::new()];
            let mut written = [0; 2];
            for _ in 0..3000 {
                for which in [0, 1, 1, 0] {
                    let start = Instant::now();
                    // SAFETY: a request of the test's, and room for all its rows.
                    written[which] = unsafe { loops[which](&asked, to.as_mut_ptr()) };
                    samples[which].push(start.elapsed().as_nanos());
                }
            }
            assert_eq!(written[0], written[1]);
            // (One in a hundred is quicker than the first; what else runs is in the second.)
            let [own, ours] = samples.map(|mut s| {
                s.sort_unstable();
                (s[s.len() / 100], s[s.len() / 2])
            });
            println!("{count} instances, {} rows: (ns undisturbed, median) the engine's loop {own:?}, ours {ours:?}", written[0]);
        }
    }
}
