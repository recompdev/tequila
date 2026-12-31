//! Light-grid index uploads. Adapted from EngineHook dfd0ad8 (GPL-3.0-or-later),
//! buffer/cpu_write.rs and sites/buffer.toml. Keep Tequila's mapping and normal
//! unlock. Only this caller knows how much of the list the writer filled.

use super::title_code::{self, Site};
use crate::title::{get, put};

// The writer (+0x544AD90) appends u32 indices from zero and returns its
// cursor. The first unlock is the cell texture's. Only the second is ours.
const WRITER: Site = Site {
    at: 0xA0_5D6F,
    bytes: &[
        0xff, 0x50, 0x18, // call [rax+18h]
        0x4c, 0x89, 0xf1, // mov rcx,r14
        0x89, 0x46, 0x24, // mov [rsi+24h],eax
        0xe8, 0x63, 0x4e, 0x48, 0x04, // call unlock
        0x48, 0x89, 0xd9, // mov rcx,rbx
    ],
};
const LIST: Site = Site {
    at: 0xA0_5D80,
    bytes: &[0xe8, 0x5b, 0x4e, 0x48, 0x04],
};
const UNLOCK: usize = 0x4E8_ABE0;

/// # Safety
/// The second lock is the writer's private 64-byte stack record. The grid
/// and its locked buffer are live through the call.
unsafe fn prefix(lock: usize, grid: usize) -> Option<u32> {
    // SAFETY: the grid constructor (+0x35DD8E0) stores capacity in indices,
    // followed by the writer's count and the index buffer record.
    unsafe {
        let capacity = get::<u32>(grid + 0x20);
        let count = get::<u32>(grid + 0x24);
        let buffer = get::<usize>(lock + 0x30);
        // A partial unlock always uploads its prefix, even for a stationary
        // grid. Keep the existing shadow diff for denser lists. At half
        // capacity an unchanged list already measured faster with the diff.
        if capacity == 0
            || count > capacity / 8
            || buffer == 0
            || buffer != get::<usize>(grid + 0x28)
        {
            return None;
        }
        // The factory at +0x35DD9FF makes a class-1, tag-45 list. The title's
        // own allocator sets bit 2 after the factory describes the buffer.
        let from = get::<usize>(lock);
        let resource = get::<usize>(lock + 0x10);
        if get::<u32>(buffer + 8) != capacity
            || get::<u16>(buffer + 0xc) & 0xfff != 4
            || get::<u16>(buffer + 0xe) != 0x188
            || get::<u16>(buffer + 0x10) != 0x168d
            || from == 0
            || from != get::<usize>(buffer + 0x18)
            || resource == 0
            || resource != get::<usize>(buffer + 0x20)
            || get::<u32>(lock + 0x18) != capacity.checked_mul(4)?
            || get::<[u64; 2]>(lock + 0x20) != [0, 0]
            || get::<u32>(lock + 0x38) != 0
            || get::<u8>(lock + 0x3c) != 2
        {
            return None;
        }
        count.checked_mul(4)
    }
}

/// The original Unmap reads the resource, offset and range (+0x10, +0x38,
/// +0x20/+0x28). It does not consume the CPU pointer or handed size.
///
/// # Safety
/// As for prefix. The lock belongs to this caller until unlock returns.
unsafe fn with_prefix<T>(lock: usize, grid: usize, unlock: impl FnOnce(usize) -> T) -> T {
    // SAFETY: the caller owns this lock and its size word, including on return.
    unsafe {
        let Some(bytes) = prefix(lock, grid) else {
            return unlock(lock);
        };
        if bytes == 0 {
            // A zero handed size means "unknown". Signal no CPU source
            // instead, preserving Buffers::unlocked's alias invalidation.
            let from = get::<usize>(lock);
            put(lock, 0usize);
            let result = unlock(lock);
            put(lock, from);
            return result;
        }
        let whole = get::<u32>(lock + 0x18);
        put(lock + 0x18, bytes);
        let result = unlock(lock);
        put(lock + 0x18, whole);
        result
    }
}

type Unlock = unsafe extern "system" fn(usize) -> u64;

unsafe extern "system" fn write_end(lock: usize, grid: usize, unlock: Unlock) -> u64 {
    // SAFETY: the checked call site supplies the lock and grid. Go through
    // the same entry point that render::hooks detours later, exactly once.
    unsafe { with_prefix(lock, grid, |at| unlock(at)) }
}

/// # Safety
/// The verified title image is mapped at base and no title thread runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: both sites lie in this build.
    unsafe { title_code::compare(base, &[&WRITER, &LIST]) }?;
    // rcx already holds the lock. Pass the grid and original call target
    // directly, without a shared slot or a hook on unrelated unlocks.
    let mut stub = vec![0x48, 0x89, 0xf2, 0x49, 0xb8]; // mov rdx,rsi / mov r8,unlock
    stub.extend((base + UNLOCK).to_le_bytes());
    stub.extend([0x48, 0xb8]); // mov rax,write_end
    stub.extend((write_end as *const () as usize).to_le_bytes());
    stub.extend([0xff, 0xe0]); // jmp rax
    // SAFETY: one complete call, with the same return address and Win64 ABI.
    unsafe { larp_loader::call_stub(base + LIST.at, LIST.bytes, &stub) }.map_err(|e| e.to_string())
}

/// # Safety
/// As for place.
pub(super) unsafe fn install(base: usize) {
    title_code::guard(
        "LARP_PC_BUFFER_EH",
        "light-grid index uploads",
        "use the lock's full size",
        || {
            // SAFETY: the caller's verified image, before title execution.
            unsafe { place(base) }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::super::title_code::image::Image;
    use super::*;
    use crate::render::{buffers::Buffers, space::Space, testgpu::Gpu};
    use std::sync::Arc;

    const CAPACITY: u32 = 15 * 32 * 32 * 36;
    const BYTES: usize = CAPACITY as usize * 4;

    // Keep the object at a stable address, just like the engine's record.
    struct List {
        buffer: Box<[u64; 9]>,
        grid: [u64; 9],
        lock: [u64; 8],
    }

    impl List {
        fn new(from: usize, capacity: u32, count: u32) -> Self {
            let mut buffer = Box::new([0; 9]);
            buffer[1] = u64::from(capacity) | (4 << 32) | (0x188 << 48);
            buffer[2] = 0x1_168d;
            buffer[3] = from as u64;
            buffer[4] = 0x1234;
            buffer[7] = from as u64;
            let mut grid = [0; 9];
            grid[4] = u64::from(capacity) | (u64::from(count) << 32);
            grid[5] = buffer.as_ptr() as u64;
            let lock = [
                from as u64,
                0,
                buffer[4],
                u64::from(capacity) * 4,
                0,
                0,
                grid[5],
                2 << 32,
            ];
            Self { buffer, grid, lock }
        }

        fn unlock<T>(&mut self, fast: bool, f: impl FnOnce(usize) -> T) -> T {
            let at = self.lock.as_mut_ptr() as usize;
            if fast {
                // SAFETY: this list owns all three records through the call.
                unsafe { with_prefix(at, self.grid.as_ptr() as usize, f) }
            } else {
                f(at)
            }
        }
    }

    #[test]
    fn empty_sparse_and_dense_writes_restore_the_lock_and_keep_unmap_arguments() {
        for n in [
            0,
            1,
            17,
            16_385,
            CAPACITY / 8,
            CAPACITY / 8 + 1,
            CAPACITY,
            CAPACITY + 1,
            u32::MAX,
        ] {
            let mut list = List::new(0x10000, CAPACITY, n);
            let before = list.lock;
            let mut expected = before;
            if n == 0 {
                expected[0] = 0;
            } else if n <= CAPACITY / 8 {
                expected[3] = u64::from(n) * 4;
            }
            let seen = list.unlock(true, |at| {
                // SAFETY: a fully initialized test lock.
                unsafe { get::<[u64; 8]>(at) }
            });
            assert_eq!(seen, expected);
            assert_eq!(list.lock, before);
        }
    }

    #[test]
    fn mismatches_keep_the_original_lock() {
        for change in [
            |l: &mut List| l.lock[0] = 0,
            |l: &mut List| l.lock[0] += 4,
            |l: &mut List| l.lock[2] = 0,
            |l: &mut List| {
                l.lock[2] = 0;
                l.buffer[4] = 0;
            },
            |l: &mut List| l.lock[3] -= 4,
            |l: &mut List| l.lock[4] = 4,
            |l: &mut List| l.lock[5] = 16,
            |l: &mut List| l.lock[6] = 0,
            |l: &mut List| l.lock[7] += 1,
            |l: &mut List| l.lock[7] = 1 << 32,
            |l: &mut List| l.grid[4] += 1,
            |l: &mut List| l.grid[5] = 0,
            |l: &mut List| l.buffer[1] ^= 1 << 32,
            |l: &mut List| l.buffer[1] ^= 1 << 48,
            |l: &mut List| l.buffer[2] |= 0x40,
            |l: &mut List| l.buffer[2] = 0x980,
            |l: &mut List| l.buffer[2] |= 2,
            |l: &mut List| {
                l.grid[4] |= 1 << 30;
                l.buffer[1] |= 1 << 30;
            },
        ] {
            let mut list = List::new(0x10000, CAPACITY, 7);
            change(&mut list);
            let before = list.lock;
            // SAFETY: the test initialized the entire lock.
            assert_eq!(
                list.unlock(true, |at| unsafe { get::<[u64; 8]>(at) }),
                before
            );
        }
    }

    #[test]
    fn checked_call_passes_the_grid_and_returns_the_unlock_result() {
        assert_eq!(WRITER.at + WRITER.bytes.len(), LIST.at);
        assert!(larp_loader::callhook::is_call_to(
            LIST.bytes, LIST.at, UNLOCK
        ));
        let sites = [&WRITER, &LIST];
        let image = Image::new(&sites);
        image.refuses_other_code(&sites, place);
        // SAFETY: only our private test image exists here.
        unsafe { place(image.base) }.unwrap();
        assert_eq!(image.read(WRITER.at, WRITER.bytes.len()), WRITER.bytes);
        // A synthetic Win64 caller (save rsi, allocate shadow space, rsi = grid)
        // and an unlock that returns the handed size. No title code runs.
        let setup = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xd6];
        let entry = LIST.at - setup.len();
        image.write(entry, &setup);
        image.write(LIST.at + 5, &[0x48, 0x83, 0xc4, 0x20, 0x5e, 0xc3]);
        image.write(UNLOCK, &[0x8b, 0x41, 0x18, 0xc3]);
        // SAFETY: the synthetic function above, with this signature.
        let run: extern "system" fn(usize, usize) -> u64 =
            unsafe { std::mem::transmute(image.base + entry) };
        let mut list = List::new(0x10000, CAPACITY, 111);
        assert_eq!(
            run(list.lock.as_mut_ptr() as usize, list.grid.as_ptr() as usize),
            444
        );
        assert_eq!(list.lock[3], BYTES as u64);
        list.lock[7] = 0;
        assert_eq!(
            run(list.lock.as_mut_ptr() as usize, list.grid.as_ptr() as usize),
            BYTES as u64
        );
    }

    #[test]
    #[ignore = "set TEQUILA_TEST_PROGRAM to the retail image, read only"]
    fn retail_grid_call() {
        let image = super::super::program_tests::lay_out();
        // SAFETY: a private copy of the checked retail image. No title code runs.
        unsafe { install(image.base) };
        // SAFETY: the verified image covers the two contiguous sites.
        unsafe {
            title_code::compare(image.base, &[&WRITER]).unwrap();
            let unchanged = title_code::compare(image.base, &[&LIST]).is_ok();
            match std::env::var("LARP_PC_BUFFER_EH").as_deref() {
                Ok("0" | "off") => assert!(unchanged),
                Err(_) | Ok("1") => assert!(!unchanged),
                _ => {}
            }
        }
    }

    #[test]
    #[ignore = "D3D12 readback across shadow and partial unlocks"]
    fn changing_counts_preserve_every_byte() {
        let gpu = Gpu::get().expect("D3D12 for readback");
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        let mut data = vec![0xa5u8; BYTES];
        let address = data.as_mut_ptr() as usize;
        let mut list = List::new(address, CAPACITY, 0);
        let object = list.buffer.as_ptr() as usize;
        // SAFETY: the object and backing storage stay live until release.
        unsafe { buffers.created(object) };
        let (window, offset) = space.place(address as u64).unwrap();
        let mut seed = 0xdad0_1785u32;
        for step in 0..32 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            // Warm the shadow, invalidate it with a partial write, and
            // cross both the 64 KiB tile boundary and the density cutoff.
            let n = match step % 8 {
                0..=2 => CAPACITY / 8 + 1 + seed % (CAPACITY / 2),
                3 => 0,
                4 => 16_385,
                5 => CAPACITY / 8,
                6 => CAPACITY / 8 + 1,
                _ => seed % (CAPACITY / 8),
            };
            list.grid[4] = u64::from(CAPACITY) | (u64::from(n) << 32);
            for (i, b) in data[..n as usize * 4].iter_mut().enumerate() {
                *b = (seed as u8).wrapping_add(i as u8);
            }
            // SAFETY: the lock refers to the live object and its storage.
            list.unlock(true, |at| unsafe { buffers.unlocked(at) });
            space.mapper().before(&gpu.queue).unwrap();
            let read = gpu.read_buffer(window, offset, BYTES as u64);
            assert!(read == data, "mismatch at step {step} after {n} indices");
        }
        buffers.released(object);
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    #[ignore = "CPU time of real buffer unlocks on mapped D3D12 memory, run optimized"]
    fn grid_unlock_cost() {
        use std::time::Instant;

        const RUNS: usize = 11;
        const CALLS: usize = 16;
        let gpu = Gpu::get().expect("D3D12 for the upload benchmark");
        let space = Arc::new(Space::new(&gpu.device).unwrap());
        let buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        let written = || {
            space
                .counts
                .written
                .load(std::sync::atomic::Ordering::Relaxed)
        };
        let small = 15 * 64 * 64;
        for (capacity, count) in [
            (small, 4_096),
            (small, small / 8),
            (CAPACITY, 0),
            (CAPACITY, 4_096),
            (CAPACITY, 36_864),
            (CAPACITY, CAPACITY / 8),
            (CAPACITY, CAPACITY / 2),
            (CAPACITY, CAPACITY),
        ] {
            let bytes = capacity as usize * 4;
            let mut data = [vec![0x45u8; bytes], vec![0x45u8; bytes]];
            let mut lists = data
                .each_mut()
                .map(|d| List::new(d.as_mut_ptr() as usize, capacity, count));
            for l in &lists {
                // SAFETY: the record and its entire backing live through release.
                unsafe { buffers.created(l.buffer.as_ptr() as usize) };
            }
            let unlock = |l: &mut List, fast| {
                // SAFETY: the lock and all its storage remain live and exclusive.
                l.unlock(fast, |at| unsafe { buffers.unlocked(at) });
            };
            for changing in [false, true] {
                if changing && count == 0 {
                    continue;
                }
                let mut times = [[0.; RUNS]; 2];
                for (i, list) in lists.iter_mut().enumerate() {
                    for _ in 0..3 {
                        unlock(list, i == 1);
                    }
                }
                for run in 0..RUNS {
                    for i in [run % 2, 1 - run % 2] {
                        let before = written();
                        let mut elapsed = std::time::Duration::ZERO;
                        for call in 0..CALLS {
                            if changing {
                                data[i][..count as usize * 4].fill(call as u8);
                            }
                            let start = Instant::now();
                            unlock(&mut lists[i], i == 1);
                            elapsed += start.elapsed();
                        }
                        times[i][run] = elapsed.as_secs_f64() * 1e6 / CALLS as f64;
                        if i == 1 && count <= capacity / 8 {
                            assert_eq!(written() - before, CALLS as u64 * u64::from(count) * 4);
                        }
                    }
                }
                let [stock, prefix] = times.map(|mut t| {
                    t.sort_unstable_by(f64::total_cmp);
                    t[RUNS / 2]
                });
                println!(
                    "{count}/{capacity} indices, changing={changing}, median us/unlock: stock {stock:.2}, EH {prefix:.2}"
                );
                space.mapper().before(&gpu.queue).unwrap();
                for d in &data {
                    let (window, offset) = space.place(d.as_ptr() as u64).unwrap();
                    let read = gpu.read_buffer(window, offset, bytes as u64);
                    assert!(read == *d, "prefix or untouched tail differs");
                }
            }
            for l in &lists {
                buffers.released(l.buffer.as_ptr() as usize);
            }
        }
        println!("{}", buffers.line());
        assert!(gpu.complaints().is_empty());
    }
}
