//! Packed console acceleration structures, after the store has relocated them.
//! Adapted from EngineHook dfd0ad8 (GPL-3.0-or-later), rt/packed-bvh-facts.
//!
//! Native has no converted piece store. Keep the CPU facts *in place*, at OS
//! page granularity, so even the address returned by the header reader stays
//! identical. Discarding leaves the pages committed and writable. Decommitting
//! here would break system::streamed, which can reissue a cached block as-is.
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows_sys::Win32::System::Memory::{DiscardVirtualMemory, MEM_RESET, PAGE_READWRITE, VirtualAlloc};

use super::image;

const PAGE: usize = 4096;
const GRANULE: usize = 64 << 10;
// Relinquishing multi-MiB ranges synchronously can stall placement for
// milliseconds. Reset the excess so Windows can reclaim it without paging it out.
const IMMEDIATE: usize = 256 << 10;
const SIZE_MASK: usize = 0x3f_ffff_ffff;
const ROOT_VTABLE: usize = 0x65f_6488;
const WINDOWS: usize = 0x9e1_dac0; // processor base, bytes, card base

// Both stores using +4b2160 finish with this call, after +4b21c0 has
// fixed the pointers and before publishing the root. Its normal destination
// (+50f75c0, console cache writeback) is a no-op in system::streamed.
const PLACED: usize = 0x4b_2194;
const CALL: [u8; 5] = [0xe8, 0x27, 0x54, 0xc4, 0x04];

// Verify all six retail readers, leave their instructions alone. The first
// four read +20, +28 and the header dword (bits 18, 19 and 24). The last
// two are inside unpack/async_unpack, replaced wholesale by render::hooks_rays.
const LOOP: &[u8] = &[
    0x48, 0x8b, 0x7b, 0x20, 0x48, 0x2b, 0x7b, 0x28, 0x49, 0x0f, 0x42, 0xfa, 0xf6, 0x44, 0x3b, 0x03, 0x01,
];
const READERS: &[(usize, &[u8])] = &[
    (0x3_7ce0, &[0xe8, 0xbb, 0x07, 0x43, 0x00]),
    (0x29_301d, &[0xe8, 0xce, 0x5e, 0x07, 0x00]),
    (0x29_326b, &[0xe8, 0x50, 0x6b, 0x26, 0x00]),
    (0x29_32f9, &[0xe8, 0xf2, 0x5b, 0x07, 0x00]),
    (0x249_0ae1, LOOP),
    (0xea_6d21, LOOP),
];

static BASE: AtomicUsize = AtomicUsize::new(0);

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    Some(usize::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

/// The size table and GPU pointer are already relocated. Validate the whole
/// table before discarding anything, including when the last entry is bad.
fn unused(objects: &[u8], gpu: &[u8]) -> Option<Vec<Range<usize>>> {
    let count = usize::from(u16::from_le_bytes(objects.get(0x10..0x12)?.try_into().ok()?));
    let table = word(objects, 0x18)?.checked_sub(objects.as_ptr() as usize)?;
    let sizes = objects.get(table..table.checked_add(count * 8)?)?;
    if table < 0x48 || word(objects, 0x20)? != gpu.as_ptr() as usize || gpu.len() > u32::MAX as usize {
        return None;
    }

    let mut spans = Vec::new();
    spans.try_reserve_exact(count * 2).ok()?;
    let mut gap = |from: usize, to: usize| {
        let start = from.next_multiple_of(PAGE);
        let end = to & !(PAGE - 1);
        if start < end {
            spans.push(start..end);
        }
    };
    let mut at = 0;
    let mut keep_through = 0;
    for size in sizes.as_chunks::<8>().0 {
        let bytes = usize::from_le_bytes(*size) & SIZE_MASK;
        if bytes == 0 {
            continue;
        }
        let structure = gpu.get(at..at + bytes)?;
        if bytes < 0x38 + 4 {
            return None;
        }
        let end = word(structure, 0x20)?;
        let len = word(structure, 0x28)?;
        let header = end.checked_sub(len).unwrap_or(0x38);
        if header > bytes - 4 || len > bytes - header {
            return None;
        }
        // Round gaps inward. A dword or offset pair crossing a page boundary
        // needs both pages, even when it shares one with the next structure.
        gap(keep_through, at);
        gap(at + 0x30, at + header);
        keep_through = at + (header + 4).max(0x30);
        at += bytes;
    }
    if at == 0 || gpu.len() - at >= GRANULE {
        return None;
    }
    gap(keep_through, gpu.len());
    Some(spans)
}

#[derive(Clone, Copy)]
#[repr(C)]
struct Chunk {
    source: usize,
    address: usize,
    bytes: usize,
}

// Prefix of the engine's map for one objects chunk and one GPU chunk.
#[derive(Clone, Copy)]
#[repr(C)]
struct Pair {
    counts: [u8; 2],
    first: usize,
    objects: Chunk,
    gpu: Chunk,
}

impl Pair {
    fn eligible(self, [cpu, bytes, card]: [usize; 3]) -> bool {
        let (a, b) = (self.objects, self.gpu);
        let Some(limit) = cpu.checked_add(bytes) else { return false };
        let Some(a_end) = a.address.checked_add(a.bytes) else { return false };
        let Some(b_end) = b.address.checked_add(b.bytes) else { return false };
        cpu != 0
            && cpu == card
            && self.counts == [1, 1]
            && self.first == a.address
            && a.source == 0x5000_0000
            && b.source == 0x6000_0000
            && a.address >= cpu
            && a_end <= limit
            && (0x48..=0x1000_0000).contains(&a.bytes)
            && b.address >= cpu
            && b_end <= limit
            && (GRANULE..=u32::MAX as usize).contains(&b.bytes)
            && b.address.is_multiple_of(GRANULE)
            && b.bytes.is_multiple_of(GRANULE)
            && (a_end <= b.address || b_end <= a.address)
    }
}

/// Split each unused span at the remaining per-resource discard budget.
fn split(spans: Vec<Range<usize>>) -> impl Iterator<Item = (Range<usize>, Range<usize>)> {
    let mut left = IMMEDIATE;
    spans.into_iter().map(move |span| {
        let now = span.len().min(left);
        left -= now;
        let mid = span.start + now;
        (span.start..mid, mid..span.end)
    })
}

/// # Safety
/// The store owns this completed map and both of its chunks until we return.
unsafe extern "system" fn placed(map: *const u8) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the first two bytes of every map are the chunk counts.
    if base == 0 || map.is_null() || unsafe { map.cast::<[u8; 2]>().read() } != [1, 1] {
        return;
    }
    // SAFETY: two entries as checked above. Native sets the windows once
    // during streamed pool initialization, before any resource is placed.
    let pair = unsafe { map.cast::<Pair>().read_unaligned() };
    let windows = unsafe { ((base + WINDOWS) as *const [usize; 3]).read() };
    if !pair.eligible(windows) {
        return;
    }
    let (a, b) = (pair.objects, pair.gpu);
    // SAFETY: the map (independent of file contents) supplies the extents.
    // No pointer from the resource is dereferenced. Both borrows end before
    // the first discard and no address is cached past this call.
    let objects = unsafe { std::slice::from_raw_parts(a.address as *const u8, a.bytes) };
    if word(objects, 0) != Some(base + ROOT_VTABLE) {
        return;
    }
    let gpu = unsafe { std::slice::from_raw_parts(b.address as *const u8, b.bytes) };
    let Some(spans) = unused(objects, gpu) else { return };
    let mut discarded = 0;
    for (now, later) in split(spans) {
        // SAFETY: full private pages of the GPU chunk, outside all CPU facts.
        // Neither operation decommits. Failure simply leaves the pages alone.
        unsafe {
            if !later.is_empty() {
                let _ = VirtualAlloc((b.address + later.start) as *const _, later.len(), MEM_RESET, PAGE_READWRITE);
            }
            if !now.is_empty() && DiscardVirtualMemory((b.address + now.start) as *mut _, now.len()) == 0 {
                discarded += now.len();
            }
        }
    }
    if discarded != 0 {
        static TOTAL: AtomicUsize = AtomicUsize::new(0);
        let old = TOTAL.fetch_add(discarded, Ordering::Relaxed);
        let total = old.wrapping_add(discarded);
        if old == 0 || old >> 28 != total >> 28 {
            tracing::info!("packed BVH: {} KiB discarded since startup", total >> 10);
        }
    }
}

/// # Safety
/// The verified program is mapped at base and has not started.
pub(super) unsafe fn install(hash: &str, base: usize) {
    if hash != image::BUILD || base == 0 || !super::enabled("LARP_PACKED_BVH") || crate::panels::f1::base::rig::on_wine() {
        return;
    }
    // Include the placement and the load of the map into rcx.
    let placement = (PLACED - 8, &[0xe8, 0x2f, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x0e][..]);
    for (at, bytes) in READERS.iter().copied().chain([placement, (PLACED, &CALL[..])]) {
        if !image::matches(base, at, bytes) {
            tracing::warn!("packed BVH: unexpected bytes at +{at:#x}, keeping the console data");
            return;
        }
    }
    BASE.store(base, Ordering::Release);
    // SAFETY: same single-map signature, verified call, before engine entry.
    if let Err(why) = unsafe { larp_loader::call_site(base + PLACED, &CALL, placed as *const () as usize) } {
        tracing::warn!("packed BVH: keeping the console data: {why}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(b: &mut [u8], at: usize, n: usize) {
        b[at..at + 8].copy_from_slice(&n.to_le_bytes());
    }

    fn objects(gpu: &[u8], sizes: &[usize]) -> Vec<u8> {
        let mut a = vec![0; 0x50 + sizes.len() * 8];
        a[0x10..0x12].copy_from_slice(&(sizes.len() as u16).to_le_bytes());
        let table = a.as_ptr() as usize + 0x50;
        put(&mut a, 0x18, table);
        put(&mut a, 0x20, gpu.as_ptr() as usize);
        for (i, size) in sizes.iter().enumerate() {
            put(&mut a, 0x50 + 8 * i, *size);
        }
        a
    }

    fn structure(b: &mut [u8], end: usize, len: usize, flags: u32) {
        put(b, 0x20, end);
        put(b, 0x28, len);
        let header = end.checked_sub(len).unwrap_or(0x38);
        b[header..header + 4].copy_from_slice(&flags.to_le_bytes());
    }

    #[test]
    fn high_fields_absent_entries_and_underflow_keep_the_original_words() {
        let mut b = vec![0xa5; 3 * GRANULE];
        let second = GRANULE + PAGE - 0x32;
        let a = objects(&b, &[second | 3 << 38, 5 << 40, GRANULE | 0x55 << 40]);
        structure(&mut b, PAGE * 3 + 0xfe, 0x100, 0x0104_0000);
        structure(&mut b[second..], 0x10, 0x101, 0x0108_0000);
        // The first dword crosses pages 2/3. The second structure's offset
        // pair ends on page 16 and its fallback header starts on page 17.
        let spans = unused(&a, &b).unwrap();
        assert_eq!(spans, [PAGE..2 * PAGE, 4 * PAGE..GRANULE, GRANULE + 2 * PAGE..b.len()]);
        let before = b.clone();
        for span in spans {
            b[span].fill(0);
        }
        for at in [0, second] {
            let h = word(&b, at + 0x20).unwrap().checked_sub(word(&b, at + 0x28).unwrap()).unwrap_or(0x38);
            assert_eq!(&b[at + 0x20..at + 0x30], &before[at + 0x20..at + 0x30]);
            assert_eq!(&b[at + h..at + h + 4], &before[at + h..at + h + 4]);
        }
    }

    #[test]
    fn every_byte_of_a_split_offset_pair_and_last_possible_header_survives() {
        let mut b = vec![0; 2 * GRANULE];
        let second = GRANULE - 0x28;
        let a = objects(&b, &[second, b.len() - second]);
        structure(&mut b, 0x100, 0x80, 0);
        let last = b.len() - second;
        structure(&mut b[second..], last, 4, u32::MAX);
        assert_eq!(unused(&a, &b).unwrap(), [PAGE..GRANULE - PAGE, GRANULE + PAGE..2 * GRANULE - PAGE]);
    }

    #[test]
    fn invalid_root_or_table_is_not_followed() {
        let b = vec![0; GRANULE];
        let mut a = objects(&b, &[GRANULE]);
        for n in 0..a.len() {
            assert_eq!(unused(&a[..n], &b), None);
        }
        let root = a.as_ptr() as usize;
        let gpu = b.as_ptr() as usize;
        for table in [0, 0x5000_0050, root, root + a.len() - 7, usize::MAX] {
            put(&mut a, 0x18, table);
            assert_eq!(unused(&a, &b), None);
        }
        put(&mut a, 0x18, root + 0x50);
        for addr in [0, 0x6000_0000, gpu + 1, usize::MAX] {
            put(&mut a, 0x20, addr);
            assert_eq!(unused(&a, &b), None);
        }
        put(&mut a, 0x20, gpu);
        a[0x10..0x12].copy_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(unused(&a, &b), None);
    }

    #[test]
    fn bad_last_structure_invalidates_the_entire_plan() {
        let mut b = vec![0; 2 * GRANULE];
        structure(&mut b, 0x200, 0x100, 1 << 24);
        for size in [0, 0x3b, GRANULE + 1, SIZE_MASK] {
            assert_eq!(unused(&objects(&b, &[GRANULE, size]), &b), None);
        }
        let a = objects(&b, &[GRANULE, GRANULE]);
        for (end, len) in [(GRANULE - 3, 0), (usize::MAX, 0), (0, usize::MAX), (GRANULE + 1, 0x100)] {
            put(&mut b, GRANULE + 0x20, end);
            put(&mut b, GRANULE + 0x28, len);
            assert_eq!(unused(&a, &b), None);
        }
        assert_eq!(unused(&objects(&b, &[]), &b), None);
        assert_eq!(unused(&objects(&b, &[0, 0]), &b), None);
        assert_eq!(unused(&objects(&b, &[GRANULE]), &b), None);
        assert_eq!(unused(&objects(&b, &[GRANULE + 1]), &b).unwrap(), [PAGE..2 * GRANULE]);
    }

    fn pair(start: usize) -> Pair {
        Pair {
            counts: [1, 1],
            first: start,
            objects: Chunk {
                source: 0x5000_0000,
                address: start,
                bytes: 256,
            },
            gpu: Chunk {
                source: 0x6000_0000,
                address: start + GRANULE,
                bytes: 3 * GRANULE,
            },
        }
    }

    #[test]
    fn immediate_limit_is_shared_across_structures_and_holes_are_untouched() {
        let g = GRANULE;
        let spans = vec![g..3 * g, 4 * g..9 * g, 10 * g..11 * g];
        assert_eq!(
            split(spans).collect::<Vec<_>>(),
            [(g..3 * g, 3 * g..3 * g), (4 * g..6 * g, 6 * g..9 * g), (10 * g..10 * g, 10 * g..11 * g)]
        );
    }

    #[test]
    fn only_a_dedicated_chunk_in_the_single_native_window_qualifies() {
        assert_eq!(size_of::<Pair>(), 64);
        assert_eq!(std::mem::offset_of!(Pair, objects), 16);
        assert_eq!(std::mem::offset_of!(Pair, gpu), 40);
        let p = pair(0x100_0000);
        let window = [p.first, 4 * GRANULE, p.first];
        assert!(p.eligible(window));
        assert!(!p.eligible([p.first, 4 * GRANULE - 1, p.first]));
        assert!(!p.eligible([p.first, 4 * GRANULE, p.first + 1]));
        assert!(!p.eligible([p.first, usize::MAX, p.first]));
        for bytes in [0, 0x800, 61441, GRANULE - 1, GRANULE + 1, usize::MAX] {
            let mut invalid = p;
            invalid.gpu.bytes = bytes;
            assert!(!invalid.eligible(window));
        }
        for address in [p.first, p.first - GRANULE, p.first + 1, usize::MAX] {
            let mut invalid = p;
            invalid.gpu.address = address;
            assert!(!invalid.eligible(window));
        }
        let mut overlapping = p;
        overlapping.objects.bytes = GRANULE + 1;
        assert!(!overlapping.eligible(window));
        let mut wrong = p;
        wrong.gpu.source = 0;
        assert!(!wrong.eligible(window));
        assert!(!Pair { first: 0, ..p }.eligible(window));
        assert!(!Pair { counts: [2, 1], ..p }.eligible(window));
    }

    fn installed(base: usize) -> Option<unsafe extern "system" fn(*const u8)> {
        // SAFETY: private copy of the verified retail image. Break each
        // reader in turn to check refusal before trying the intact group.
        unsafe {
            for (at, bytes) in READERS.iter().copied().chain([(PLACED - 8, &[0xe8][..])]) {
                assert!(image::matches(base, at, bytes));
                let first = (base + at) as *mut u8;
                first.write(0xcc);
                install(image::BUILD, base);
                assert!(image::matches(base, PLACED, &CALL));
                first.write(bytes[0]);
            }
            install("wrong build", base);
            assert!(image::matches(base, PLACED, &CALL));
            install(image::BUILD, base);
            assert!(READERS.iter().all(|&(at, bytes)| image::matches(base, at, bytes)));
            if !super::super::enabled("LARP_PACKED_BVH") || crate::panels::f1::base::rig::on_wine() {
                assert!(image::matches(base, PLACED, &CALL));
                return None;
            }
            assert!(!image::matches(base, PLACED, &CALL));
            let next = base + PLACED + 5;
            let rel = ((next - 4) as *const i32).read_unaligned();
            Some(std::mem::transmute::<usize, unsafe extern "system" fn(*const u8)>(
                next.wrapping_add_signed(rel as isize),
            ))
        }
    }

    fn resident(chunk: Chunk) -> usize {
        use windows::Win32::System::ProcessStatus::{K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
        use windows::Win32::System::Threading::GetCurrentProcess;
        let mut pages: Vec<_> = (0..chunk.bytes)
            .step_by(PAGE)
            .map(|offset| PSAPI_WORKING_SET_EX_INFORMATION {
                VirtualAddress: (chunk.address + offset) as *mut _,
                ..Default::default()
            })
            .collect();
        // SAFETY: one initialized request per page, read the returned Valid bit.
        unsafe {
            assert!(K32QueryWorkingSetEx(GetCurrentProcess(), pages.as_mut_ptr().cast(), size_of_val(&pages[..]) as u32).as_bool());
            pages.iter().filter(|p| p.VirtualAttributes.Flags & 1 != 0).count()
        }
    }

    #[test]
    #[ignore = "requires TEQUILA_TEST_PROGRAM and the retail core_bvh4 pack on Windows"]
    fn retail_placement_preserves_both_structures_and_releases_resident_pages() {
        use std::io::{Read, Seek, SeekFrom};
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, VirtualFree};
        let base = super::super::program_tests::lay_out().base;
        let Some(hook) = installed(base) else { return };
        let program = std::path::PathBuf::from(std::env::var_os("TEQUILA_TEST_PROGRAM").unwrap());
        let mut file = std::fs::File::open(program.with_file_name("pack/core_bvh4/core_bvh4.rpf")).unwrap();
        let mut decoder = larp_deflate::Decompressor::new().unwrap();
        // One two-structure resource and one larger than the immediate limit.
        // The offsets and compressed sizes are only for these offline fixtures.
        for (offset, compressed, a, b, entries) in [
            (0xfad010, 10308, 256, 3 * GRANULE, &[(0, 125952), (126208, 40448)][..]),
            (0x11f010, 41972, 208, 12 * GRANULE, &[(0, 732928)][..]),
        ] {
            file.seek(SeekFrom::Start(offset)).unwrap();
            let mut packed = vec![0; 0x50 + compressed];
            file.read_exact(&mut packed).unwrap();
            // SAFETY: private image and test allocation. Only the verified
            // leaf readers, pointer fixup and installed call stub run.
            unsafe {
                let start = VirtualAlloc(std::ptr::null(), GRANULE + b, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) as usize;
                assert_ne!(start, 0);
                let mut map = pair(start);
                map.objects.bytes = a;
                map.gpu.bytes = b;
                let at = (&raw const map).cast::<u8>();
                ((base + WINDOWS) as *mut [usize; 3]).write([start, GRANULE + b, start]);
                let relocate: unsafe extern "system" fn(*const u8, usize) = std::mem::transmute(base + 0x4da_62a0);
                let usable: unsafe extern "system" fn(usize, *mut u8) -> u8 = std::mem::transmute(base + 0x46_84a0);
                let asks: unsafe extern "system" fn(usize) -> u8 = std::mem::transmute(base + 0x30_8ef0);
                let header: unsafe extern "system" fn(*mut u64, usize) -> usize = std::mem::transmute(base + 0x4f_9dc0);
                let check = || {
                    for &(off, rounded) in entries {
                        let structure = map.gpu.address + off;
                        let (mut flag, mut size) = (9, 0);
                        assert_eq!((usable(structure, &mut flag), flag, asks(structure)), (1, 0, 1));
                        assert_eq!((header(&mut size, structure), size), (structure + 256, rounded));
                    }
                };
                let mut times = [std::time::Duration::ZERO; 17];
                let mut left = 0;
                for elapsed in &mut times {
                    // Refill the same committed memory, as on a stream pool cache hit.
                    let root = std::slice::from_raw_parts_mut(start as *mut u8, a);
                    let gpu = std::slice::from_raw_parts_mut(map.gpu.address as *mut u8, b);
                    assert_eq!(decoder.zlib(&packed[..0x50], root), Ok(a));
                    assert_eq!(decoder.zlib(&packed[0x50..], gpu), Ok(b));
                    assert_eq!(word(root, 0x18), Some(0x5000_0000 + a - 48));
                    assert_eq!(word(root, 0x20), Some(0x6000_0000));
                    for &(off, _) in entries {
                        assert_eq!(word(gpu, off + 0x20), word(gpu, off + 0x28).and_then(|v| v.checked_add(256)));
                    }
                    put(root, 0, base + ROOT_VTABLE);
                    relocate(at, start + 0x18);
                    relocate(at, start + 0x20);
                    check();
                    assert_eq!(resident(map.gpu), b / PAGE);
                    let began = std::time::Instant::now();
                    hook(at);
                    *elapsed = began.elapsed();
                    left = resident(map.gpu);
                    check();
                    let unused = b / PAGE - entries.len();
                    assert!((entries.len()..=b / PAGE - unused.min(IMMEDIATE / PAGE)).contains(&left));
                }
                times.sort_unstable();
                println!(
                    "retail BVH: {} -> {left} resident 4 KiB pages, median {:?} over 17 placements",
                    b / PAGE,
                    times[8]
                );
                assert_ne!(VirtualFree(start as *mut _, 0, MEM_RELEASE), 0);
            }
        }
    }
}
