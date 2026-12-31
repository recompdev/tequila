//! A list that goes on after its end.
//!
//! One of the engine's jobs collects the queues that still have work of the card's in them (64 at the most), and goes round them until each is through,
//! for thirty steps at the most. A queue that is through is taken out: what is behind it moves up. Whether to go round again it asks of a count all
//! threads share, not of its own list. So when another thread gives a queue work just as the last one is taken out, it goes on with an empty list:
//! takes the same queue out once more, and moves up eight bytes less than nothing, past the end of the thread's stack. The game is over.
//!
//! A player's game ended so twice, shortly after a teleport, when very much is loaded at once. The job ends with its list now. The queue that got
//! work meanwhile is the next one's.
//!
//! From Darner (7e3f2378, GPL-3.0-or-later).

use crate::engine::title_code::{self, Site};

/// Where a queue is out and the list gets shorter by one.
const AT: usize = 0x053F_EB7B;
const HAS: [u8; 10] = [
    0x8B, 0x46, 0x04, // mov eax, [rsi+4]
    0xFF, 0xC8, // dec eax
    0x89, 0x46, 0x04, // mov [rsi+4], eax
    0xEB, 0xAF, // jmp on
];
const LIST: Site = Site { at: AT, bytes: &HAS };
/// The end of the job is right behind it.
const GETS: [u8; 10] = [
    0xFF, 0x4E, 0x04, // dec dword ptr [rsi+4]
    0x8B, 0x46, 0x04, // mov eax, [rsi+4]
    0x75, 0xB1, // jnz on
    0x66, 0x90,
];

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    unsafe {
        title_code::compare(base, &[&LIST])?;
        larp_loader::patch(base + AT, &HAS, &GETS).map_err(|e| e.to_string())
    }
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    // SAFETY: the mapped program of the build, before any thread of the game runs.
    title_code::guard(title_code::GUARDS, "a list of work that went on after its end", "much loading at once can end the game", || unsafe { place(base) });
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

    /// Runs the bytes on a list of `count`: whether they go on, with how many, and what the list says then.
    fn run(bytes: &[u8; 10], count: u32) -> (bool, u32, u32) {
        const FROM: usize = 0x60;
        // push rsi; mov rsi, rcx; jmp to the bytes
        let mut code = vec![0x56, 0x48, 0x89, 0xCE, 0xEB, (FROM - 6) as u8];
        // On (0x47 before the bytes, as in the engine): bts rax, 32; pop rsi; ret
        code.resize(FROM - 0x47, 0xCC);
        code.extend([0x48, 0x0F, 0xBA, 0xE8, 0x20, 0x5E, 0xC3]);
        code.resize(FROM, 0xCC);
        code.extend(bytes);
        // The end: pop rsi; ret
        code.extend([0x5E, 0xC3]);
        let mut list = [64, count];
        // SAFETY: a page of our own with the code above, which keeps the registers a function has to keep.
        let said = unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            page.cast::<u8>().copy_from_nonoverlapping(code.as_ptr(), code.len());
            let f: extern "system" fn(*mut [u32; 2]) -> u64 = std::mem::transmute(page);
            let said = f(&mut list);
            VirtualFree(page, 0, MEM_RELEASE);
            said
        };
        assert_eq!(list[0], 64);
        (said >> 32 == 1, said as u32, list[1])
    }

    #[test]
    fn a_list_ends_when_the_last_is_out() {
        for count in [64, 3, 2] {
            assert_eq!(run(&super::HAS, count), (true, count - 1, count - 1));
            assert_eq!(run(&super::GETS, count), (true, count - 1, count - 1));
        }
        assert_eq!(run(&super::HAS, 1), (true, 0, 0), "the mistake");
        assert_eq!(run(&super::GETS, 1), (false, 0, 0));
    }
}
