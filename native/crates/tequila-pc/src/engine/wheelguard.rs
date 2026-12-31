//! A guard for the supported build against what a wheel stands on being let go while the wheels are seen to.
//!
//! The task of a vehicle's physics asks for each wheel how fast the ground under it moves (`+0x2c6290`). It keeps what
//! the wheel stands on as a number (`+0x118` of the wheel) and looks it up in the title's table each time it needs it:
//! at `+0x2c7604` and `+0x2c76fa` it tests the entry for null, at `+0x2c7759` too, but at `+0x2c7b38` it passes the
//! entry on as it is. When another thread empties the entry in between, `+0x26e850` reads `+0x38` of null:
//! `0xc0000005 (read 0x38)` at `+0x26ea7a` (seen twice, once in v0.8.2 and once in v1.0.0, with the same calls on the
//! stack).
//!
//! With an empty entry, this goes on where the function goes for a wheel whose ground does not move (`+0x2c7812`): the
//! speed was set to zero at `+0x2c76e2`. It does not help where the entry is emptied later still, inside `+0x26e850`.
//! Off with `LARP_WHEEL_GUARD=0`. RVAs are from the preferred base `0x140000000`; the image's BLAKE3 hash is checked,
//! and the bytes of the site before anything is written.

/// The first 16 hex digits of the supported build's BLAKE3 hash.
const KNOWN_BUILD: &str = "b99f876b74d4a77f";

/// `mov rdx, [rax+rcx]; mov ecx, [rsp+0x30]`: the entry, and an argument of the call that follows.
const READ: usize = 0x002c_7b38;
const READ_OLD: [u8; 8] = [0x48, 0x8b, 0x14, 0x08, 0x8b, 0x4c, 0x24, 0x30];
/// The next step for a wheel whose ground does not move.
const STILL: usize = 0x002c_7812;

/// Stand-in for the two reads; the stack is 8 lower in it. The title uses neither the flags nor, at [`STILL`], any
/// register set since its own jump there (`+0x2c7aff`).
///
/// ```text
/// mov rdx, [rax+rcx]; mov ecx, [rsp+0x38]
/// test rdx, rdx; jz none; ret
/// none: add qword [rsp], STILL - (READ + 5); ret
/// ```
fn stub() -> [u8; 23] {
    let mut code = [0u8; 23];
    code[..8].copy_from_slice(&READ_OLD);
    code[7] += 8;
    code[8..18].copy_from_slice(&[0x48, 0x85, 0xd2, 0x74, 0x01, 0xc3, 0x48, 0x81, 0x04, 0x24]);
    code[18..22].copy_from_slice(&(STILL as i32 - (READ as i32 + 5)).to_le_bytes());
    code[22] = 0xc3;
    code
}

fn guard_enabled(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| v.trim() == "0")
}

/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(blake3_hex: &str, base: usize) {
    if !guard_enabled(std::env::var("LARP_WHEEL_GUARD").ok().as_deref()) {
        return;
    }
    if !blake3_hex.to_ascii_lowercase().starts_with(KNOWN_BUILD) {
        return;
    }
    // SAFETY: the caller's promise; `call_stub` checks the site's bytes against the disassembly before it writes, and no
    // branch enters them but at the first.
    match unsafe { larp_loader::call_stub(base + READ, &READ_OLD, &stub()) } {
        Ok(()) => tracing::info!(
            "wheel guard: a wheel whose ground is gone stands on still ground (LARP_WHEEL_GUARD=0 turns it off)"
        ),
        Err(e) => tracing::warn!(?e, "wheel guard: not installed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the stub as the title would: called with `rax` and `rcx` set, with the argument at `[rsp+0x30]`.
    fn run(entry: u64) -> (u64, u64, u64) {
        use windows_sys::Win32::System::Memory::*;
        // push rbx; sub rsp, 0x40; mov dword [rsp+0x30], 0x1234; mov rax, rcx; mov rbx, rdx; xor ecx, ecx
        // call stub (at 0x100); then the ordinary way: mov r9d, 1; jmp out
        let mut code = vec![0xccu8; 0x200];
        let head = [
            0x53, 0x48, 0x83, 0xec, 0x40, 0xc7, 0x44, 0x24, 0x30, 0x34, 0x12, 0, 0, 0x48, 0x89, 0xc8, 0x48, 0x89, 0xd3, 0x31,
            0xc9,
        ];
        code[..head.len()].copy_from_slice(&head);
        let call = head.len();
        code[call] = 0xe8;
        code[call + 1..call + 5].copy_from_slice(&(0x100i32 - (call as i32 + 5)).to_le_bytes());
        // mov eax, WAY; mov [rbx], rax; mov [rbx+8], rdx; mov [rbx+16], rcx; add rsp, 0x40; pop rbx; ret
        let out = |way: u8| {
            [
                0xb8, way, 0, 0, 0, 0x48, 0x89, 0x03, 0x48, 0x89, 0x53, 0x08, 0x48, 0x89, 0x4b, 0x10, 0x48, 0x83, 0xc4, 0x40,
                0x5b, 0xc3,
            ]
        };
        code[call + 5..call + 27].copy_from_slice(&out(1));
        code[0x80..0x80 + 22].copy_from_slice(&out(2));
        let mut stub = stub();
        stub[18..22].copy_from_slice(&(0x80i32 - (call as i32 + 5)).to_le_bytes());
        code[0x100..0x100 + stub.len()].copy_from_slice(&stub);
        let mut got = [0u64; 3];
        // SAFETY: a page of our own, with the code above in it, which keeps to the calling convention.
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
            let f: unsafe extern "system" fn(*const u64, *mut u64) = std::mem::transmute(page);
            f(&entry, got.as_mut_ptr());
            VirtualFree(page, 0, MEM_RELEASE);
        }
        (got[0], got[1], got[2])
    }

    #[test]
    fn an_entry_is_passed_on_and_an_empty_one_leaves() {
        assert_eq!(run(0x5678), (1, 0x5678, 0x1234));
        assert_eq!(run(0).0, 2);
    }

    #[test]
    fn the_way_out_is_the_titles_own() {
        let skip = i32::from_le_bytes(stub()[18..22].try_into().unwrap());
        assert_eq!((READ + 5).wrapping_add_signed(skip as isize), STILL);
    }

    #[test]
    fn on_unless_zero() {
        assert!(guard_enabled(None));
        assert!(guard_enabled(Some("1")));
        assert!(!guard_enabled(Some("0")));
    }
}
