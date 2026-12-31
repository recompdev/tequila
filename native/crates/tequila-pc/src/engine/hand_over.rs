//! Publish finished graphics lists before waiting for the next recording job.
//! Adapted from MochaMishu's LarpSandwich Native, engine/hand_over.rs (GPL-3.0-or-later).
//!
//! Recording can finish out of order. The render thread gives each job its turn, waits for
//! its event, then appends its lists in frame order. A worker may submit during its turn.
//! The reference flushes the unlocked row just before granting the next turn, but only
//! with async compute disabled. Tequila also lends compute contexts to larger pools.
//!
//! Change only the size test inside the engine's graphics append. The engine already
//! owns the row here and has counted it. It still registers the job's callback, posts
//! the row and advances its signal itself. This avoids any extra access to the row
//! even with lending. Both the turn and the event stay intact. The split scheduler
//! can release deferred wakes at the wait.

use super::title_code::{self, Site};

// r14 = &job.turn, r12 = jobs left including this one. After the event, append the job,
// advance r14 by 0x30 and loop. The call at +0x43C3D69 goes through a tail jump.
const ORDERED: Site = Site {
    at: 0x43C_3D41,
    bytes: &[
        0x4C, 0x8D, 0x35, 0x40, 0x81, 0x87, 0x05, 0x4C, 0x89, 0xF1, 0x49, 0x8D, 0x6E, 0xD8, 0xE8,
        0xBC, 0x91, 0x1E, 0x01, 0x49, 0x8B, 0x4E, 0xF0, 0xE8, 0x73, 0x47, 0xDB, 0xFB, 0x49, 0x8B,
        0x4E, 0xE8, 0x4C, 0x89, 0x79, 0x18, 0x48, 0x89, 0x69, 0x20, 0xE8, 0x32, 0xC9, 0xDA, 0x00,
        0x49, 0x83, 0xC6, 0x30, 0x49, 0xFF, 0xCC, 0x75, 0xD1,
    ],
};
const AFTER_APPEND: usize = 0x43C_3D6E;
const CLEARED: Site = Site {
    at: 0x55C_C04D,
    bytes: &[0xC6, 0x41, 0x20, 0x00],
};
const DONE: Site = Site {
    at: 0x4DE_B5B6,
    bytes: &[0xC6, 0x46, 0x20, 0x01],
};
const APPEND: Site = Site {
    at: 0x517_06A0,
    bytes: &[0xE9, 0x2B, 0x3C, 0x13, 0xFB],
};
// Push r15, r14, r13, r12, rsi, rdi, rbp, rbx and reserve 0x48 bytes.
const ENTRY: Site = Site {
    at: 0x2A_42D0,
    bytes: &[
        0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC,
        0x48,
    ],
};
// A forced submission skips the size test. Otherwise eax = (next - first) mod 256.
const COUNT: Site = Site {
    at: 0x2A_4500,
    bytes: &[
        0xB0, 0x01, 0xF6, 0xC1, 0x01, 0x75, 0x1C, 0x8B, 0x05, 0xC7, 0x19, 0x34, 0x07, 0x31, 0xC9,
        0x2B, 0x05, 0xBB, 0x19, 0x34, 0x07, 0x0F, 0x92, 0xC1, 0xC1, 0xE1, 0x08, 0x01, 0xC8,
    ],
};
const LIMIT: Site = Site {
    at: 0x2A_451D,
    bytes: &[0x83, 0xF8, 0x20, 0x0F, 0x93, 0xC0],
};
// Only al survives the test. The callback path reloads its arguments and sets its own flags.
const CALLBACK: Site = Site {
    at: 0x2A_4523,
    bytes: &[0x48, 0x8B, 0x73, 0x18, 0x48, 0x85, 0xF6, 0x74, 0x4A],
};
const POST: Site = Site {
    at: 0x2A_4576,
    bytes: &[
        0x84, 0xC0, 0x74, 0x11, 0x48, 0x8D, 0x0D, 0x17, 0xC9, 0x33, 0x07, 0x48, 0x8D, 0x54, 0x24,
        0x30, 0xE8, 0xF5, 0x6C, 0xE1, 0x04,
    ],
};
const SITES: &[&Site] = &[
    &ORDERED, &CLEARED, &DONE, &APPEND, &ENTRY, &COUNT, &LIMIT, &CALLBACK, &POST,
];

// The reference found that sending even one list added calls without saving time.
const EARLY: u32 = 8;
const NORMAL: u32 = 32;

extern "system" fn allowed() -> u8 {
    // The renderer can hold back a frame's end and run work from the next in front of it.
    // Keep its usual batches whenever that mode is available, including after settings changes.
    u8::from(!crate::render::will_end_beside())
}

/// Called only through the stub at LIMIT. The append's 0x88-byte frame and this call's
/// return address put the original caller at rsp+0x90, saved r12 at +0x70 and r14 at +0x80.
/// The next job's done byte is 0x30 - 0x28 + 0x20 bytes from the current turn word.
/// Sample it once as a hint only. A worker finishing concurrently can at most change the
/// batch size. Its event remains the sole authority for consuming its lists.
#[unsafe(naked)]
unsafe extern "system" fn threshold() {
    core::arch::naked_asm!(
        "cmp eax, {normal}",
        "jae 2f",
        "cmp eax, {early}",
        "jb 2f",
        "cmp [rsp + 0x90], r10", // Only the ordered append, never a worker kick.
        "jne 2f",
        "cmp dword ptr [rsp + 0x70], 1",
        "jbe 2f", // Never look past the wave.
        "mov rcx, [rsp + 0x80]",
        "cmp byte ptr [rcx + 0x28], 0",
        "jne 2f",
        "jmp r11", // Tail call with the append's aligned Win64 shadow space.
        "2:",
        "cmp eax, {normal}",
        "setae al",
        "ret",
        normal = const NORMAL,
        early = const EARLY,
    )
}

fn stub(base: usize, policy: extern "system" fn() -> u8) -> Vec<u8> {
    let mut code = vec![0x49, 0xBA]; // mov r10, ordered caller's return address
    code.extend((base + AFTER_APPEND).to_le_bytes());
    code.extend([0x49, 0xBB]); // mov r11, policy
    code.extend((policy as usize).to_le_bytes());
    code.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip] (preserve eax)
    code.extend((threshold as *const () as usize).to_le_bytes());
    code
}

/// # Safety
/// As for [`super::install`], before the split scheduler changes the wait.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: the verified idle image. No branch enters between cmp and setae.
    unsafe {
        title_code::compare(base, SITES)?;
        larp_loader::call_stub(base + LIMIT.at, LIMIT.bytes, &stub(base, allowed))
    }
    .map_err(|e| e.to_string())
}

/// # Safety
/// As for [`place`].
pub(super) unsafe fn install(base: usize) {
    if !super::enabled("LARP_PC_HAND_OVER") {
        tracing::info!("graphics batches: keeping the engine's limit (LARP_PC_HAND_OVER)");
        return;
    }
    // SAFETY: by contract.
    match unsafe { place(base) } {
        Ok(()) => {
            tracing::info!("graphics batches: send {EARLY} or more lists before a recording wait")
        }
        Err(why) => tracing::warn!("graphics batches: keeping the engine's limit ({why})"),
    }
}

#[cfg(test)]
mod tests {
    use super::title_code::image::Image;
    use super::*;

    #[test]
    fn a_mismatch_anywhere_leaves_the_whole_group_alone() {
        Image::new(SITES).refuses_other_code(SITES, place);
    }

    #[test]
    fn startup_only_changes_the_compare_and_honours_rollback() {
        let image = Image::new(SITES);
        // SAFETY: a private copy of all the sites, still idle.
        unsafe { install(image.base) };
        for site in SITES {
            let bytes = image.read(site.at, site.bytes.len());
            if site.at == LIMIT.at && super::super::enabled("LARP_PC_HAND_OVER") {
                assert_eq!((bytes[0], bytes[5]), (0xE8, 0x90));
            } else {
                assert_eq!(bytes, site.bytes, "+{:#x}", site.at);
            }
        }
    }

    /// The native caller, tail jump, prologue, ring count, size test and forced branch.
    /// Replace list copying with a jump and return al instead of posting to a GPU.
    /// The second caller supplies identical registers from a different return address.
    type Append = unsafe extern "system" fn(word: usize, left: u32, forced: u32) -> u8;
    struct Row {
        image: Image,
        ordered: Append,
        other: Append,
    }

    const FIRST: usize = 0x75E_5ED0;

    impl Row {
        fn new(policy: Option<extern "system" fn() -> u8>) -> Self {
            let image = Image::new(SITES);
            if let Some(policy) = policy {
                // SAFETY: exactly the private code checked in place(), still idle.
                unsafe {
                    larp_loader::call_stub(
                        image.base + LIMIT.at,
                        LIMIT.bytes,
                        &stub(image.base, policy),
                    )
                }
                .unwrap();
            }
            image.write(FIRST, &[0; 8]);
            let jump = ENTRY.at + ENTRY.bytes.len();
            image.write(jump, &[0xE9]);
            image.write(jump + 1, &((COUNT.at - jump - 5) as u32).to_le_bytes());
            image.write(
                CALLBACK.at,
                &[
                    0x48, 0x83, 0xC4, 0x48, 0x5B, 0x5D, 0x5F,
                    0x5E, // add rsp,48h and pop saved registers
                    0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3,
                ],
            );
            let caller = |after: usize| {
                let before = [
                    0x41, 0x54, 0x41, 0x56, 0x48, 0x83, 0xEC,
                    0x28, // save r12, r14 and reserve shadow space
                    0x49, 0x89, 0xCE, 0x41, 0x89, 0xD4, 0x44, 0x89,
                    0xC1, // word, left and forced -> r14, r12d and cl
                ];
                let start = after - 5 - before.len();
                image.write(start, &before);
                if after != AFTER_APPEND {
                    image.write(after - 5, &[0xE8]);
                    image.write(after - 4, &((APPEND.at - after) as u32).to_le_bytes());
                }
                image.write(
                    after,
                    &[0x48, 0x83, 0xC4, 0x28, 0x41, 0x5E, 0x41, 0x5C, 0xC3],
                );
                // SAFETY: the Win64 function above, alive as long as image.
                unsafe { std::mem::transmute::<usize, Append>(image.base + start) }
            };
            Self {
                ordered: caller(AFTER_APPEND),
                other: caller(AFTER_APPEND + 0x100),
                image,
            }
        }

        fn set(&self, first: u32, next: u32) {
            // SAFETY: the two aligned, private ring indices committed in new().
            unsafe { ((self.image.base + FIRST) as *mut [u32; 2]).write([first, next]) };
        }
    }

    extern "system" fn no_overlap() -> u8 {
        1
    }

    extern "system" fn overlap() -> u8 {
        0
    }

    #[test]
    fn every_ring_position_and_size_with_and_without_a_wait() {
        let row = Row::new(Some(no_overlap));
        let mut jobs = [0u8; 2 * 0x30];
        for first in 0..256u32 {
            for next in 0..256u32 {
                row.set(first, next);
                let count = (next + 256 - first) % 256;
                for done in [0, 1] {
                    jobs[0x30 + 0x20] = done;
                    let word = jobs.as_ptr() as usize + 0x28;
                    // SAFETY: both job records live through this call.
                    let sent = unsafe { (row.ordered)(word, 2, 0) };
                    assert_eq!(
                        sent,
                        u8::from(count >= if done == 0 { 8 } else { 32 }),
                        "{first} {next} {done}"
                    );
                }
            }
        }
    }

    #[test]
    fn only_an_unfinished_successor_in_this_wave_can_lower_the_limit() {
        let row = Row::new(Some(no_overlap));
        let held = Row::new(Some(overlap));
        let jobs = [0u8; 2 * 0x30];
        let word = jobs.as_ptr() as usize + 0x28;
        for count in 0..256 {
            row.set(0, count);
            held.set(0, count);
            let usual = u8::from(count >= 32);
            // SAFETY: only a non-final ordered call may inspect the next job.
            unsafe {
                assert_eq!((row.other)(0, 86, 0), usual);
                assert_eq!((row.ordered)(0, 1, 0), usual);
                assert_eq!((row.ordered)(0, 86, 1), 1, "force bypasses both limits");
                assert_eq!((held.ordered)(word, 86, 0), usual);
                assert_eq!((row.ordered)(word, 86, 0), u8::from(count >= 8));
            }
        }
    }

    #[test]
    fn a_stall_publishes_only_the_completed_prefix_before_the_next_turn() {
        // A slow ninth job, then a long run of already recorded jobs and one last wait.
        // One list per job, beginning near wrap. End the final batch as the engine does.
        let wave = |row: Row| {
            let mut jobs = [[0u8; 0x30]; 86];
            for (i, job) in jobs.iter_mut().enumerate() {
                job[0x20] = u8::from(i != 8 && i != 85);
            }
            let mut posts = Vec::new();
            let mut first = 0;
            for i in 0..jobs.len() {
                jobs[i][0x20] = 1; // this job's event was taken
                let end = i + 1;
                row.set((250 + first) % 256, (250 + end as u32) % 256);
                let word = jobs.as_ptr() as usize + i * 0x30 + 0x28;
                // SAFETY: the contiguous records and the exact remaining length of the wave.
                let send = unsafe { (row.ordered)(word, (jobs.len() - i) as u32, 0) };
                if send != 0 || end == jobs.len() {
                    posts.push(first..end as u32);
                    first = end as u32;
                }
            }
            posts
        };
        assert_eq!(wave(Row::new(None)), [0..32, 32..64, 64..86]);
        assert_eq!(
            wave(Row::new(Some(no_overlap))),
            [0..8, 8..40, 40..72, 72..85, 85..86]
        );
    }

    #[test]
    #[ignore = "in isolation with TEQUILA_TEST_PROGRAM, LARP_PC_BESIDE=0x5c43 and LARP_LIGHTING_SPLIT=1"]
    fn fits_retail_lending_and_deferred_wakes() {
        use super::super::{beside, image, order, places, program_tests, split, threads};
        let base = program_tests::lay_out().base;
        // SAFETY: a hash-verified, private copy. No title code runs.
        unsafe {
            larp_loader::taken_for_own_program();
            threads::recording_threads(base);
            threads::activate(base).unwrap();
            assert!(beside::get().is_some());
            place(base).unwrap();
            order::install(base, places().unwrap()).unwrap();
        }
        assert!(split::active());
        assert!(image::matches(base, LIMIT.at, &[0xE8]));
        assert!(
            image::matches(base, 0x43C_3D4F, &ORDERED.bytes[14..19]),
            "original turn"
        );
        assert!(
            !image::matches(base, 0x43C_3D58, &ORDERED.bytes[23..28]),
            "split owns the wait"
        );
        assert!(image::matches(
            base,
            AFTER_APPEND - 5,
            &ORDERED.bytes[40..45]
        ));
    }

    /// Cost of the size decision only. No recording, driver submission or GPU time.
    #[test]
    #[ignore = "CPU microbenchmark, run with --nocapture --test-threads=1"]
    fn batch_decision_cost() {
        use std::hint::black_box;
        use std::time::Instant;

        const CALLS: u32 = 200_000;
        let rows = [Row::new(None), Row::new(Some(allowed))];
        for row in &rows {
            row.set(250, 4); // ten pending across the wrap
        }
        for done in [1u8, 0] {
            let mut jobs = [0u8; 2 * 0x30];
            jobs[0x30 + 0x20] = done;
            let word = jobs.as_ptr() as usize + 0x28;
            let mut samples = [[0u128; 11]; 2];
            for round in 0..11 {
                for index in [round % 2, 1 - round % 2] {
                    let append = rows[index].ordered;
                    let start = Instant::now();
                    for _ in 0..CALLS {
                        // SAFETY: both records and the code stay live for the sample.
                        black_box(unsafe { append(word, 2, 0) });
                    }
                    samples[index][round] = start.elapsed().as_nanos();
                }
            }
            let [stock, early] = samples.map(|mut times| {
                times.sort_unstable();
                times[5] as f64 / f64::from(CALLS)
            });
            println!(
                "next done={done}, median ns/check over {CALLS} calls, stock {stock:.2}, hand_over {early:.2}"
            );
        }
    }
}
