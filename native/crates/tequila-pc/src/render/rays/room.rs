//! From Nerr 7.1 (5bf70b4, GPL-3.0-or-later).
//! Room for ray-tracing structures below Ultra (`LARP_RT_ROOM`, from Fidelity-Hustler `c87610f7`).
//!
//! Levels 1 and 2 get 384 new entries per frame and 500 MiB from the engine, where Ultra (level 3)
//! gets 1,024 and 700 MiB. In busy streets at high resolutions, what comes last gets no entry and
//! its shadow arrives late or flickers. On cards with >= 9 GiB VRAM, levels 1 and 2 receive Ultra's
//! pool budget while preserving their own [`WAY`] byte (so detailed-model policy is unchanged).
//!
//! Level 0 (Low, what Series S has) keeps its pool, but gets level 1's room for the corners of moving objects ([`CORNERS`]). Cars and
//! people of the scene take their corners there anew each frame, also those that are not built again. (A car of a single part does not from
//! level 3 of its model on.) The engine asks for them with [`TAKE_CORNERS`], and the first one that does not fit fills the room up: what comes
//! behind it finds none either, not even the coarse model a car falls back to. Such a car is in no ray-traced picture until there is room
//! again, so a car that stands still can leave and enter its puddle with the traffic near the camera. Low has room for 1,048,576 corners,
//! Medium and High for three times that, Ultra for six. The
//! engine makes its two buffers from the same number right after [`SETUP`]: 12 bytes a corner and twice 4, so 40 MiB more.
//!
//! Low, and Medium with Series S's settings, also get 500 MiB for the structures of a frame instead of 250 ([`BYTES`]), the engine's own number for the
//! larger console. What goes past the limit is left out of the frame and given back, and asked for again in the next one: in a place that needs more,
//! the engine throws structures out and builds them anew in every frame, as many as a frame may have. It is a limit and not memory: only what is dealt
//! out has some. Cards with less than 7 GiB keep 250: it was only tried with 8 GB. (From Darner 5c4ab2d7 by Avngr001, GPL-3.0-or-later.)
//!
//! `LARP_RT_ROOM=0` keeps engine defaults; `LARP_RT_ROOM=1` forces Ultra room on every card.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

const SETUP: usize = 0x0325_E740;
const CALL: usize = 0x00BF_B0D8;
const CALL_BYTES: [u8; 5] = [0xE8, 0x63, 0x36, 0x66, 0x02];
/// A byte `SETUP` writes for level 3 alone: whether an object may use its detailed model for rays.
const WAY: usize = 0x0840_D8E2;
static IMAGE: AtomicUsize = AtomicUsize::new(0);

/// For how many corners of moving objects a frame has room, and how many are taken in this one so far.
const CORNERS: usize = 0x0842_07DC;
const CORNERS_TAKEN: usize = 0x0840_D90C;
/// Takes them: `(corners, geometries) -> whether there was room`.
const TAKE_CORNERS: usize = 0x0007_51C0;
/// The room at Low, and at Medium and High.
const LOW: u32 = 0x10_0000;
const MEDIUM: u32 = 0x30_0000;
/// What makes it safe to change: the two numbers `SETUP` writes, the two buffers made from them, who asks for room, and who counts what is taken.
const CORNERS_CODE: &[(usize, &[u8])] = &[
    (0x0325_E759, &[0xC7, 0x05, 0x79, 0x20, 0x1C, 0x05, 0x00, 0x00, 0x10, 0x00]),
    (0x0325_E7D0, &[0xC7, 0x05, 0x02, 0x20, 0x1C, 0x05, 0x00, 0x00, 0x30, 0x00]),
    (0x00BF_B18E, &[0x8B, 0x15, 0x48, 0x56, 0x82, 0x07]),
    (0x00BF_B1FC, &[0x8B, 0x1D, 0xDA, 0x55, 0x82, 0x07]),
    (TAKE_CORNERS, &[0x03, 0x0D, 0x46, 0x87, 0x39, 0x08, 0x8B, 0x05, 0x10, 0xB6, 0x3A, 0x08, 0x39, 0xC1, 0x76, 0x08, 0x89, 0x05, 0x36, 0x87, 0x39, 0x08]),
    (0x04EE_032A, &[0x8B, 0x3D, 0xDC, 0xD5, 0x52, 0x03]),
    (0x04EE_03B0, &[0x03, 0x7E, 0x1C, 0x89, 0x3D, 0x53, 0xD5, 0x52, 0x03]),
];
/// Where [`SETUP`] writes how many bytes the structures of a frame may take: at Low (`mov qword ptr [..], imm32`), and at Medium with Series S's settings
/// (`mov eax, imm32`). As they are, and with the larger console's number.
const BYTES: [(usize, &[u8], &[u8]); 2] = [
    (
        0x0325_E763,
        &[0x48, 0xC7, 0x05, 0x72, 0x20, 0x1C, 0x05, 0x00, 0x00, 0xA0, 0x0F],
        &[0x48, 0xC7, 0x05, 0x72, 0x20, 0x1C, 0x05, 0x00, 0x00, 0x40, 0x1F],
    ),
    (0x0325_E7E1, &[0xB8, 0x00, 0x00, 0xA0, 0x0F], &[0xB8, 0x00, 0x00, 0x40, 0x1F]),
];

/// Whether a card with so many bytes (0: not known) is large enough for them. (One sold with 8 GB says a little less.)
fn has_bytes(card: u64) -> bool {
    card == 0 || card >= 7 << 30
}

/// Both or none: another build of the program keeps its own.
///
/// # Safety
/// The retail image is mapped at `base` and has not started yet.
unsafe fn more_bytes(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    if let Some((at, ..)) = BYTES.iter().find(|(at, was, _)| unsafe { std::slice::from_raw_parts((base + at) as *const u8, was.len()) } != *was) {
        return Err(format!("other code at +{at:#x}"));
    }
    // SAFETY: by contract; the bytes were compared.
    BYTES.iter().try_for_each(|(at, was, now)| unsafe { larp_loader::patch(base + at, was, now) }.map_err(|e| format!("+{at:#x}: {e}")))
}

/// All of [`CORNERS_CODE`] is there.
static CORNERS_KNOWN: AtomicBool = AtomicBool::new(false);

/// The room for corners at `level`, where the engine has `own`.
fn corners(level: u32, own: u32) -> u32 {
    if level == 0 && own == LOW { MEDIUM } else { own }
}

/// How full the room for corners gets. It is looked at where structures of instances are built, behind the frame's objects.
#[derive(Default)]
pub(in crate::render) struct Fill {
    looks: AtomicU64,
    full: AtomicU64,
    most: AtomicU32,
    room: AtomicU32,
}

impl Fill {
    /// # Safety
    /// The retail image is mapped at `base`.
    pub(in crate::render) unsafe fn look(&self, base: usize) {
        if CORNERS_KNOWN.load(Ordering::Acquire) {
            // SAFETY: two numbers of the engine's, whose code is known.
            let [taken, room] = unsafe { [CORNERS_TAKEN, CORNERS].map(|at| ((base + at) as *const u32).read_volatile()) };
            self.saw(taken, room);
        }
    }

    fn saw(&self, taken: u32, room: u32) {
        if room == 0 {
            return;
        }
        self.looks.fetch_add(1, Ordering::Relaxed);
        // (What did not fit has filled it up: see above.)
        self.full.fetch_add((taken >= room).into(), Ordering::Relaxed);
        self.most.fetch_max(taken, Ordering::Relaxed);
        self.room.store(room, Ordering::Relaxed);
    }

    /// For the counters' line; nothing before the first look.
    pub(super) fn line(&self) -> String {
        let looks = self.looks.load(Ordering::Relaxed);
        if looks == 0 {
            return String::new();
        }
        let [most, room] = [&self.most, &self.room].map(|n| n.load(Ordering::Relaxed));
        format!("; corners of moving objects: at most {most} of {room} in a frame, full at {} of {looks} looks", self.full.load(Ordering::Relaxed))
    }
}

/// Whether `level` gets Ultra's room on a card with `card` bytes of VRAM.
fn roomy(level: u32, card: u64, asked: Option<&str>) -> bool {
    matches!(level, 1 | 2)
        && match asked.map(str::trim) {
            Some(v) if !crate::render::dlss_inputs::unless_off(Some(v)) => false,
            Some("1") => true,
            _ => card >= 9 << 30,
        }
}

/// Calls `original(level)`, then if `roomy` applies level 3's pool budget while keeping `level`'s `WAY`.
///
/// # Safety
/// `way` must point to the engine's `WAY` byte.
unsafe fn sized(level: u32, roomy: bool, way: *mut u8, original: impl Fn(u32)) {
    original(level);
    if roomy {
        // SAFETY: by contract.
        let own = unsafe { way.read() };
        original(3);
        // SAFETY: by contract.
        unsafe { way.write(own) };
    }
}

unsafe extern "system" fn setup(level: u32) {
    let base = IMAGE.load(Ordering::Acquire);
    // SAFETY: the engine function whose call site we replaced.
    let original: unsafe extern "system" fn(u32) = unsafe { std::mem::transmute(base + SETUP) };
    let is_roomy = roomy(level, crate::render::card_memory(), std::env::var("LARP_RT_ROOM").ok().as_deref());
    // SAFETY: `base + WAY` is verified retail build address.
    unsafe { sized(level, is_roomy, (base + WAY) as *mut u8, |lvl| original(lvl)) };
    if is_roomy {
        tracing::info!("the engine: BVH level {level} received Ultra's pool budget (1024 new/frame, 700 MiB)");
    }
    if CORNERS_KNOWN.load(Ordering::Acquire) {
        let room = (base + CORNERS) as *mut u32;
        // SAFETY: the number `original` has just written, on its thread; the buffers are made from it after this call.
        unsafe {
            let own = room.read();
            let now = corners(level, own);
            if now != own {
                room.write(now);
                tracing::info!("the engine: structures for rays at Low have room for {now} corners of moving objects a frame, as at Medium (it had {own})");
            }
        }
    }
}

/// Replaces the single call to `SETUP` at `CALL` so levels 1 and 2 get Ultra's room on 9 GiB+ GPUs.
///
/// # Safety
/// The retail image is mapped at `base` and has not started yet.
pub(in crate::render) unsafe fn install(base: usize) -> Result<(), String> {
    let at = base + CALL;
    // SAFETY: retail image mapped at `base`, single-threaded before game start.
    let actual: [u8; 5] = unsafe { (at as *const [u8; 5]).read_unaligned() };
    if actual != CALL_BYTES {
        return Err(format!("RT room: unexpected call bytes at +{CALL:#x}: {actual:02x?}"));
    }
    IMAGE.store(base, Ordering::Release);
    // SAFETY: the same.
    let other = CORNERS_CODE.iter().find(|(rva, code)| unsafe { std::slice::from_raw_parts((base + rva) as *const u8, code.len()) } != *code);
    if let Some((rva, _)) = other {
        tracing::warn!("RT room: corners of moving objects keep the engine's room, other code at +{rva:#x}");
    }
    CORNERS_KNOWN.store(other.is_none(), Ordering::Release);
    if has_bytes(crate::render::card_memory()) {
        // SAFETY: by contract.
        match unsafe { more_bytes(base) } {
            Ok(()) => tracing::info!("the engine: structures for rays may take 500 MiB at Low as well, not 250"),
            Err(e) => tracing::warn!("RT room: structures at Low keep the engine's 250 MiB: {e}"),
        }
    }
    // SAFETY: verified call bytes and unstarted image; `call_site` handles >2 GiB trampolines.
    unsafe { larp_loader::call_site(at, &CALL_BYTES, setup as *const () as usize) }
        .map_err(|e| format!("RT room: hook at +{CALL:#x}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_below_ultra_get_ultra_room_without_changing_way() {
        const GIB: u64 = 1 << 30;
        assert_eq!([0, 1, 2, 3, 4].map(|l| roomy(l, 16 * GIB, None)), [false, true, true, false, false]);
        assert_eq!([None, Some("0"), Some(" 1 ")].map(|a| roomy(2, 8 * GIB, a)), [false, false, true]);
        assert!(!roomy(2, 24 * GIB, Some("0")));
        assert_eq!(
            CALL + 5 + u32::from_le_bytes(CALL_BYTES[1..].try_into().unwrap()) as usize,
            SETUP
        );
        for (level, is_roomy, want_size, want_way) in [(2, false, 500, 0u8), (2, true, 700, 0), (3, false, 700, 1)] {
            let (size, mut way) = (std::cell::Cell::new(0), 9u8);
            let ptr = &raw mut way;
            // SAFETY: local byte pointer.
            unsafe {
                sized(level, is_roomy, ptr, |l| {
                    size.set(if l == 3 { 700 } else { 500 });
                    ptr.write(u8::from(l == 3));
                });
            }
            assert_eq!((size.get(), way), (want_size, want_way));
        }
    }

    #[test]
    fn structures_at_low_get_the_larger_consoles_bytes_and_other_code_stays() {
        let number = |code: &[u8]| u32::from_le_bytes(code[code.len() - 4..].try_into().unwrap()) >> 20;
        for (at, was, now) in BYTES {
            assert_eq!((number(was), number(now)), (250, 500), "{at:#x}");
            assert_eq!(was[..was.len() - 4], now[..now.len() - 4], "only the number is another");
        }
        assert_eq!([0, 4 << 30, 6 << 30, 7 << 30, 8 << 30].map(has_bytes), [true, false, false, true, true]);
    }

    #[test]
    fn low_alone_gets_mediums_room_for_corners() {
        assert_eq!([0, 1, 2, 3, 4].map(|level| corners(level, LOW)), [MEDIUM, LOW, LOW, LOW, LOW]);
        // Nothing but the engine's own number is changed, so never to a smaller one.
        assert_eq!([0, MEDIUM, 0x60_0000].map(|own| corners(0, own)), [0, MEDIUM, 0x60_0000]);
    }

    #[test]
    fn the_line_says_how_full_the_room_for_corners_was() {
        let fill = Fill::default();
        assert_eq!(fill.line(), "");
        fill.saw(7, 0);
        assert_eq!(fill.line(), "", "there is no room before the engine has made it");
        [10, LOW, 20].iter().for_each(|&taken| fill.saw(taken, LOW));
        assert_eq!(fill.line(), "; corners of moving objects: at most 1048576 of 1048576 in a frame, full at 1 of 3 looks");
    }

    /// The engine's own code: at Low, one car too many leaves nothing for those behind it; with the change they are all in.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn a_car_too_many_at_low_no_longer_takes_the_others_room() {
        /// Objects and geometries taken in a frame, and for how many geometries there is room.
        const OBJECTS: usize = 0x0840_DC50;
        const GEOMETRIES: usize = 0x0840_DC54;
        const GEOMETRY_ROOM: usize = 0x0840_DC6C;
        /// How many bytes the structures of a frame may take.
        const ROOM_BYTES: usize = 0x0842_07E0;
        /// All else `SETUP` writes, but the corners' room.
        const SIZES: [usize; 8] = [0x0842_07D8, 0x0842_07E4, 0x0842_07E8, 0x0842_07EC, 0x0840_D8E1, 0x0840_D920, 0x0840_D924, WAY];
        let base = crate::engine::program_tests::lay_out().base;
        // SAFETY: the test's own image, of which nothing else runs. (At Low and Ultra `SETUP` only writes numbers.)
        let (read, write) = unsafe {
            (|at: usize| ((base + at) as *const u32).read_unaligned(), |at: usize, to: u32| ((base + at) as *mut u32).write_unaligned(to))
        };
        // SAFETY: the engine's functions, with their arguments. The second one only counts.
        let (own, take): (unsafe extern "system" fn(u32), unsafe extern "system" fn(u32, u32) -> u8) =
            unsafe { (std::mem::transmute(base + SETUP), std::mem::transmute(base + TAKE_CORNERS)) };
        // Cars of a frame, one behind the other: which are in? (What is taken is counted elsewhere in the engine, once there was room.)
        let frame = |cars: &[u32]| -> Vec<bool> {
            [CORNERS_TAKEN, OBJECTS, GEOMETRIES].iter().for_each(|&at| write(at, 0));
            write(GEOMETRY_ROOM, 0x1800);
            let one = |&corners: &u32| {
                // SAFETY: as above.
                let fits = unsafe { take(corners, 1) } != 0;
                if fits {
                    write(CORNERS_TAKEN, read(CORNERS_TAKEN) + corners);
                }
                fits
            };
            cars.iter().map(one).collect()
        };
        // Four near the camera, then one that is far away and stands still. It has a place when there are three.
        let (busy, quiet) = ([300_000, 300_000, 300_000, 300_000, 5_000], [300_000, 300_000, 300_000, 5_000]);

        // SAFETY: as above.
        unsafe { own(0) };
        assert_eq!(read(CORNERS), LOW);
        assert_eq!(read(ROOM_BYTES) >> 20, 250);
        let sizes = SIZES.map(read);
        assert_eq!(frame(&quiet), [true; 4]);
        assert_eq!(frame(&busy), [true, true, true, false, false]);
        assert_eq!(read(CORNERS_TAKEN), LOW, "it is full, though 148,576 were left");

        // SAFETY: nothing of the image runs.
        unsafe { install(base) }.unwrap();
        // SAFETY: what the call goes to now.
        let ours: unsafe extern "system" fn(u32) = unsafe {
            let to = ((base + CALL + 1) as *const i32).read_unaligned();
            std::mem::transmute((base + CALL + 5).wrapping_add_signed(to as isize))
        };
        // SAFETY: as above.
        unsafe { ours(0) };
        assert_eq!((read(CORNERS), read(ROOM_BYTES) >> 20, SIZES.map(read)), (MEDIUM, 500, sizes), "nothing else is changed");
        assert_eq!(frame(&quiet), [true; 4]);
        assert_eq!(frame(&busy), [true; 5]);
        // SAFETY: as above.
        unsafe { ours(3) };
        assert_eq!(read(CORNERS), 0x60_0000, "Ultra's own");
    }
}
