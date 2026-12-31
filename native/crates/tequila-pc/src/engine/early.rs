//! A loading-screen allocation can observe a zero frame heap before startup
//! publishes its layout. Adapted from LarpSandwich Native (MochaMishu),
//! engine/early.rs, after Darner's frame_pools.rs, GPL-3.0-or-later.
//!
//! Intercept only the two failed size checks. At the later int3 instructions
//! (+0x31F50 and +0x3202C) the title already owns its assertion lock. Retrying
//! there would bypass the corresponding unlock.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
use windows_sys::Win32::System::Threading::Sleep;

use super::{image, patch_pair};

// Layout writes the packed limits, base, alignment offset, then the three
// turn addresses (+0xCC8570, +0xCC8616, +0xCC8631, +0xCC8651).
const STATE: usize = 0x77A_E340;
const BEGINS: usize = 0x77A_E310;
const OFFSET: usize = 0x77A_E2A0;
const TURNS: usize = 0x77A_E1D0;
const TLS_INDEX: usize = 0x6E0_8B2C;
const TIMEOUT: Duration = Duration::from_secs(10);
static BASE: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static REQUESTED: AtomicUsize = AtomicUsize::new(0);

// Each error path opens with mov ecx, [rip + TLS_INDEX].
const ABOVE: (usize, &[u8]) = (0x3_1F27, &[0x8B, 0x0D, 0xFF, 0x6B, 0xDD, 0x06]);
const BELOW: (usize, &[u8]) = (0x3_1FFF, &[0x8B, 0x0D, 0x27, 0x6B, 0xDD, 0x06]);
const RELOAD: usize = 0x3_1EC6;
const CHECKS: &[(usize, &[u8])] = &[
    // Recompute rbx from offset + base - turn, restore the alignment in
    // rdi and load r14 again before selecting the direction in bpl.
    (
        RELOAD,
        &[
            0x42, 0x8B, 0x1C, 0xA1, 0x4A, 0x03, 0x1C, 0xE6, 0x48, 0x8D, 0x0D, 0xFB, 0xC2, 0x77,
            0x07, 0x48, 0x89, 0xC7, 0x4B, 0x8D, 0x04, 0x64, 0x48, 0x2B, 0x1C, 0xC1, 0x48, 0x8D,
            0x05, 0x59, 0xC4, 0x77, 0x07, 0x4E, 0x8B, 0x34, 0xE0, 0x40, 0x84, 0xED, 0x0F, 0x84,
            0xE1, 0, 0, 0,
        ],
    ),
    // cmp r14d, r15d / jle success, cmp esi, ebp / jle success.
    (0x3_1F1E, &[0x45, 0x39, 0xFE, 0x0F, 0x8E, 0x80, 0, 0, 0]),
    (0x3_1FF7, &[0x39, 0xEE, 0x0F, 0x8E, 0x90, 0, 0, 0]),
];

/// Only the all-zero initial state qualifies. Either half can be nonzero
/// for a genuine allocation failure, including an exhausted heap.
fn wait(base: usize, heap: usize, observed: u64, timeout: Duration) -> bool {
    if base == 0 || observed != 0 || !(1..6).contains(&heap) {
        return false;
    }
    // SAFETY: aligned, permanent globals of the verified image. Read the
    // last publication first. A zero alignment offset is valid.
    let read = |rva| unsafe { AtomicU64::from_ptr((base + rva) as *mut u64).load(Acquire) };
    let start = Instant::now();
    loop {
        if read(TURNS + 24 * heap) != 0 {
            // A published heap with no space left is a real failure.
            return read(BEGINS + 8 * heap) != 0 && read(STATE + 8 * heap) != 0;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        // SAFETY: sleep only the requesting thread, before the assertion lock.
        unsafe { Sleep(1) };
    }
}

extern "system" fn retry(heap: usize, observed: u64) -> bool {
    #[cfg(test)]
    REQUESTED.store(heap, Release);
    // SAFETY: preserve the caller's thread-local error on either exit.
    let last = unsafe { GetLastError() };
    let ready = wait(BASE.load(Acquire), heap, observed, TIMEOUT);
    unsafe { SetLastError(last) };
    ready
}

/// The allocator's frame is already aligned with Win64 call space. Its live
/// values (heap r12, limits r14, alignment rdi) are nonvolatile. On recovery
/// re-enter just after the division, with its quotient in rax. The title
/// recomputes the alignment bias and does its own atomic allocation.
#[unsafe(naked)]
unsafe extern "system" fn failed<const SITE: usize, const TOP: usize>() {
    core::arch::naked_asm!(
        "mov rcx, r12",
        "mov rdx, r14",
        "call {retry}",
        "mov r10, [rip + {base}]",
        "test al, al",
        "jz 2f",
        "lea rcx, [r10 + {offset}]",
        "lea rsi, [r10 + {begins}]",
        "mov rax, rdi",
        "mov ebp, {top}",
        "add r10, {reload}",
        "jmp r10",
        // Reproduce the displaced TLS-index load on real failures and timeouts.
        "2:",
        "mov ecx, [r10 + {tls}]",
        "add r10, {resume}",
        "jmp r10",
        retry = sym retry, base = sym BASE, offset = const OFFSET, begins = const BEGINS,
        top = const TOP, reload = const RELOAD, tls = const TLS_INDEX, resume = const SITE + 6,
    )
}

/// # Safety
/// The verified retail image is mapped at base and no title thread runs yet.
pub(super) unsafe fn install(hash: &str, base: usize) -> Result<(), String> {
    if hash != image::BUILD || base == 0 || !super::enabled("LARP_PC_EARLY_HEAPS") {
        return Ok(());
    }
    for &(rva, bytes) in CHECKS {
        if !image::matches(base, rva, bytes) {
            tracing::warn!(
                "early frame heaps: unexpected code at title+{rva:#x}, keeping original allocator"
            );
            return Ok(());
        }
    }
    // A six-byte jump through a nearby pointer fits exactly over the load,
    // leaving the loader's following TLS access alone.
    let slots = match larp_loader::near_data(base + ABOVE.0, 16) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!("early frame heaps: {e}, keeping original allocator");
            return Ok(());
        }
    };
    let targets = [
        failed::<{ ABOVE.0 }, 1> as *const () as usize,
        failed::<{ BELOW.0 }, 0> as *const () as usize,
    ];
    // SAFETY: slots holds two aligned pointers for the life of the image.
    // Both fall-through sites are verified and installed as a pair.
    unsafe {
        (slots as *mut [usize; 2]).write(targets);
        patch_pair::apply(
            base,
            "early frame heap retry",
            [ABOVE, BELOW],
            |i, at, old| {
                let disp = i32::try_from((slots + i * 8) as i64 - (at + 6) as i64)
                    .map_err(|e| e.to_string())?;
                let mut jump = [0xFF, 0x25, 0, 0, 0, 0];
                jump[2..].copy_from_slice(&disp.to_le_bytes());
                larp_loader::patch(at, old, &jump).map_err(|e| e.to_string())?;
                if i == 1 {
                    BASE.store(base, Release);
                }
                Ok(())
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::title_code::image::Image;
    use super::*;

    #[test]
    fn only_a_zero_initial_read_of_a_real_heap_can_wait() {
        for (base, heap, observed) in [
            (0, 1, 0),
            (1, 0, 0),
            (1, 6, 0),
            (1, usize::MAX, 0),
            (1, 1, 1),
            (1, 5, 1 << 32),
        ] {
            assert!(!wait(base, heap, observed, Duration::ZERO));
        }
    }

    #[test]
    fn a_partial_layout_times_out_until_the_last_address_is_published() {
        let image = Image::new(&[]);
        image.write(TURNS, &[0; STATE + 48 - TURNS]);
        for heap in 1..6 {
            let ready = || wait(image.base, heap, 0, Duration::ZERO);
            assert!(!ready());
            image.write(STATE + 8 * heap, &(8192u64 << 32).to_le_bytes());
            assert!(!ready());
            image.write(BEGINS + 8 * heap, &0x1_0000_1000u64.to_le_bytes());
            assert!(!ready());
            image.write(TURNS + 24 * heap, &0x1_0000_1000u64.to_le_bytes());
            assert!(ready());
            assert!(!wait(image.base, heap, 8192, Duration::ZERO));
            image.write(STATE + 8 * heap, &0u64.to_le_bytes());
            assert!(!ready());
        }
    }

    #[test]
    fn a_mismatched_second_site_leaves_the_first_load_intact() {
        let test = Image::new(&[]);
        for &(rva, bytes) in CHECKS {
            test.write(rva, bytes);
        }
        test.write(ABOVE.0, ABOVE.1);
        test.write(BELOW.0, &[0x90; 6]);
        // SAFETY: only test memory, with no running title threads.
        unsafe { install(image::BUILD, test.base).unwrap() };
        assert_eq!(test.read(ABOVE.0, 6), ABOVE.1);
        assert_eq!(test.read(BELOW.0, 6), [0x90; 6]);
    }

    #[test]
    #[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM)"]
    fn retail_allocator_retries_both_directions_before_taking_the_assertion_lock() {
        let base = super::super::program_tests::lay_out().base;
        // SAFETY: only the isolated allocator in this test's private image runs.
        unsafe { install(image::BUILD, base).unwrap() };
        let on = super::super::enabled("LARP_PC_EARLY_HEAPS");
        for (site, old) in [ABOVE, BELOW] {
            assert_eq!(image::matches(base, site, old), !on);
        }
        if !on {
            return;
        }
        type Allocate = unsafe extern "system" fn(usize, u8, u32, usize, u32) -> usize;
        // On a genuine failure, return the displaced TLS index through the
        // allocator's epilogue instead of entering the assertion machinery.
        const FAILED: u32 = 0xABCD;
        // SAFETY: replace only the following GS load in this private image.
        unsafe {
            ((base + TLS_INDEX) as *mut u32).write(FAILED);
            for (site, old) in [ABOVE, BELOW] {
                let at = site + old.len();
                let mut exit = [0x89, 0xC8, 0xE9, 0, 0, 0, 0, 0xCC, 0xCC];
                exit[3..7].copy_from_slice(&((0x3_20CB - at - 7) as i32).to_le_bytes());
                larp_loader::patch(
                    base + at,
                    &[0x65, 0x48, 0x8B, 0x14, 0x25, 0x58, 0, 0, 0],
                    &exit,
                )
                .unwrap();
            }
        }
        // SAFETY: signature of the verified allocator. It returns addresses
        // without accessing their contents. Its globals live in the test copy.
        let allocate: Allocate = unsafe { std::mem::transmute(base + 0x3_1E30) };
        const AT: u64 = 0x2_1234_5000;
        const SIZE: u64 = 18 << 20;
        for (heap, top) in [(1usize, 1), (2, 0)] {
            let state = STATE + 8 * heap;
            let begins = BEGINS + 8 * heap;
            let turn = TURNS + 24 * heap;
            let store = |rva: usize, n| unsafe {
                AtomicU64::from_ptr((base + rva) as *mut u64).store(n, Release)
            };
            let layout = || {
                store(state, SIZE << 32);
                store(begins, AT);
                unsafe { ((base + OFFSET + heap * 4) as *mut u32).write(0x50) };
                store(turn, AT);
            };
            let ask = || unsafe {
                [
                    allocate(2044, top, 4, 1, heap as u32),
                    allocate(100, top, 4, 3, heap as u32),
                ]
            };
            REQUESTED.store(0, Release);
            layout();
            let normal = ask();
            assert_eq!(REQUESTED.load(Acquire), 0);
            assert!(
                normal
                    .iter()
                    .all(|&p| (AT..AT + SIZE).contains(&(p as u64)))
            );
            for rva in [state, begins, turn] {
                store(rva, 0);
            }
            unsafe { ((base + OFFSET + heap * 4) as *mut u32).write(0) };
            std::thread::scope(|s| {
                s.spawn(|| {
                    let start = Instant::now();
                    while REQUESTED.load(Acquire) != heap {
                        assert!(start.elapsed() < TIMEOUT);
                        std::thread::sleep(Duration::from_millis(1));
                    }
                    layout();
                });
                assert_eq!(ask(), normal);
            });
            store(state, (SIZE << 32) | SIZE);
            assert_eq!(ask(), [FAILED as usize; 2]);
        }
    }
}
