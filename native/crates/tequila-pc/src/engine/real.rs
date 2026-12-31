//! The game's program in memory at the place it is made for, so that single functions of it can run in a test: what is changed is tried with the
//! engine's own code. `TEQUILA_TEST_PROGRAM=<the game's exe>`. (Nothing of the game starts: a test calls what needs nothing but its arguments, the
//! program's own variables, and the few bytes of a thread's data that [`Real::run`] puts there.)
//! From LarpSandwich Native (`engine/real.rs`, GPL-3.0-or-later).
use std::os::windows::fs::FileExt as _;

use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

pub(super) struct Real {
    pub(super) base: usize,
    /// A thread's data, all noughts but the mark that it has been set up, and the list with it at every place.
    list: Vec<usize>,
    data: Vec<u8>,
}

impl Real {
    pub(super) fn new() -> Real {
        const BASE: usize = 0x1_4000_0000;
        let file = std::fs::File::open(std::env::var_os("TEQUILA_TEST_PROGRAM").expect("TEQUILA_TEST_PROGRAM")).unwrap();
        let mut head = vec![0u8; 0x1000];
        file.seek_read(&mut head, 0).unwrap();
        let info = larp_pe::ImageInfo::parse(&std::fs::read(std::env::var_os("TEQUILA_TEST_PROGRAM").unwrap()).unwrap()).unwrap();
        // SAFETY: memory of its own, as large as the program, and each part within it.
        unsafe {
            let at = VirtualAlloc(BASE as *const _, info.size_of_image as usize, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE);
            assert_eq!(at as usize, BASE, "the place the program is made for is free");
            std::slice::from_raw_parts_mut(at.cast::<u8>(), 0x400).copy_from_slice(&head[..0x400]);
            for s in &info.sections {
                file.seek_read(std::slice::from_raw_parts_mut((BASE + s.rva as usize) as *mut u8, s.file_size as usize), s.file_offset.into()).unwrap();
            }
        }
        let mut data = vec![0u8; 0x1_4000];
        data[8] = 1;
        Real { base: BASE, list: vec![data.as_ptr() as usize; 256], data }
    }

    /// A thread's data, for what a function looks for in it.
    pub(super) fn of_thread(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// Runs something that calls the engine's functions. (It may do nothing else that a thread's own data is needed for: no log, no `assert!`.)
    pub(super) fn run<T>(&self, what: impl FnOnce() -> T) -> T {
        let own: usize;
        // SAFETY: the thread's own pointer to its list, which is put back.
        unsafe {
            std::arch::asm!("mov {}, gs:[0x58]", out(reg) own, options(nostack));
            std::arch::asm!("mov gs:[0x58], {}", in(reg) self.list.as_ptr(), options(nostack));
            let done = what();
            std::arch::asm!("mov gs:[0x58], {}", in(reg) own, options(nostack));
            done
        }
    }

    pub(super) fn put<T: Copy>(&self, rva: usize, value: T) {
        // SAFETY: a variable of the program's.
        unsafe { ((self.base + rva) as *mut T).write_unaligned(value) };
    }

    pub(super) fn get<T: Copy>(&self, rva: usize) -> T {
        // SAFETY: as above.
        unsafe { ((self.base + rva) as *const T).read_unaligned() }
    }
}

impl Drop for Real {
    fn drop(&mut self) {
        // SAFETY: what `new` took; nothing of it runs any more.
        unsafe { VirtualFree(self.base as *mut _, 0, MEM_RELEASE) };
    }
}
