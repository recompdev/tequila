// VODKA Continued, 2026-12-27. Adapted from Darner aa6a3bd0 by TrustNo1 (GPL-3.0-or-later).
//! A request that is emptied while the engine works on it.
//!
//! The engine goes through the open requests of its objects again and again: once what a request asks for is there, it is given to the object and the
//! request is over. Before that it looks whether the request still holds something, tells whoever listens that it is in work, and waits for the object's lock.
//! In between the request can be emptied, by the one who was told or by another thread, and the engine goes on with what it no longer holds: a crash
//! that reads at 0x28. Two players met it, one of them in each of the two ways.
//!
//! Such a request is left alone now. The next turn finds it empty at once, for which the engine has a way of its own.

/// Where the engine reads what the request holds for the last time.
const AT: usize = 0x01EC_8C2F;
/// It reads it, sets up a mask in r12, and passes over what has a bit at 0x28.
const HAS: [u8; 24] = [
    0x48, 0x8B, 0x47, 0x10, // mov rax, [rdi+10h]
    0x49, 0xBC, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, // mov r12, 0FFFFFFFF00000000h
    0x80, 0x78, 0x28, 0, // cmp byte ptr [rax+28h], 0
    0x0F, 0x88, 0x0C, 0x01, 0, 0, // js next
];
/// The same, and passes over nothing too. (rbp has 1 0000 0000h on every way to here; one less than nought has the sign the jump goes by.)
const GETS: [u8; 24] = [
    0x48, 0x8B, 0x47, 0x10, // mov rax, [rdi+10h]
    0x4C, 0x6B, 0xE5, 0xFF, // imul r12, rbp, -1
    0x48, 0xFF, 0xC8, // dec rax
    0x78, 0x04, // js the jump
    0x80, 0x78, 0x29, 0, // cmp byte ptr [rax+29h], 0
    0x0F, 0x88, 0x0D, 0x01, 0, 0, // the jump: js next
    0x90,
];

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    unsafe { super::change(base, AT, &HAS, &GETS, "a request that was emptied") }
}

#[cfg(test)]
mod tests {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};

    /// Runs the bytes on a request: whether they passed over it, and what r12 has after them.
    fn run(bytes: &[u8; 24], request: &[usize; 3]) -> (bool, u64) {
        // push rdi; push rbp; push r12; mov rdi, rcx; mov rbp, 100000000h
        let mut code = vec![0x57, 0x55, 0x41, 0x54, 0x48, 0x89, 0xCF, 0x48, 0xBD, 0, 0, 0, 0, 1, 0, 0, 0];
        code.extend(bytes);
        // xor ecx, ecx; the end: mov [rdx], r12; mov eax, ecx; pop r12; pop rbp; pop rdi; ret
        let end = [0x4C, 0x89, 0x22, 0x89, 0xC8, 0x41, 0x5C, 0x5D, 0x5F, 0xC3];
        let next = code.len() + 0x10C;
        code.extend([0x31, 0xC9]);
        code.extend(end);
        code.resize(next, 0xCC);
        // next: mov ecx, 1; the end
        code.extend([0xB9, 1, 0, 0, 0]);
        code.extend(end);
        let mut mask = 0;
        // SAFETY: a page of our own with the code above, which keeps the registers a function has to keep.
        let passed = unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            page.cast::<u8>().copy_from_nonoverlapping(code.as_ptr(), code.len());
            let f: extern "system" fn(*const [usize; 3], *mut u64) -> u32 = std::mem::transmute(page);
            let passed = f(request, &mut mask);
            VirtualFree(page, 0, MEM_RELEASE);
            passed
        };
        (passed == 1, mask)
    }

    #[test]
    fn an_emptied_request_is_passed_over_and_the_others_go_as_before() {
        const MASK: u64 = 0xFFFF_FFFF_0000_0000;
        let mut held = [0u8; 64];
        for (state, passes) in [(0u8, false), (1, false), (0x7F, false), (0x80, true), (0xFF, true)] {
            held[0x28] = state;
            // (The bytes beside it say the other thing.)
            (held[0x27], held[0x29]) = (!state, !state);
            let request = [0, 0, held.as_ptr() as usize];
            assert_eq!(run(&super::HAS, &request), (passes, MASK), "the engine's own, {state:#x}");
            assert_eq!(run(&super::GETS, &request), (passes, MASK), "{state:#x}");
        }
        assert_eq!(run(&super::GETS, &[0, 0, 0]), (true, MASK));
    }
}
