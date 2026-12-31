//! Ported from Darner (darner-loader `callhook.rs`, v2026.12.04.01).
//!
//! Small hooks in the title's code: a `call rel32` redirected to a thunk
//! (call-site redirect), or a function entry turned into a jump to one
//! (entry hook). Same mechanism as the static TLS redirect (`crate::tls`):
//! generated code on a page within `rel32` reach of the image, the title's
//! bytes rewritten while no title code runs, after checking them.
//!
//! The thunk saves every volatile register, the flags and xmm0-5, calls a
//! routine of ours with a pointer to the saved general registers
//! ([`Regs`]), restores everything, runs the bytes it replaced (an entry
//! hook's prologue; nothing for a call site) and jumps on to the original
//! code: the title sees the same registers, flags and stack as without it.
//! The routine runs on a 16-byte aligned stack with its shadow space.
//!
//! A routine may replace [`Regs::ret`] (the return address of the call
//! being made) with an [`after_stub`]: the function then returns there,
//! the stub calls a second routine with the function's `rax` and a slot to
//! put the real return address in, and returns there with `rax` and xmm0
//! as the function left them.
//! Chaining an existing script update hook adapted from Ememas07/tequila (GPL-3.0-or-later).

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, bail};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// The general registers as the thunk saved them, lowest address first;
/// `ret` is the return address on the stack (writable: see the module).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Regs {
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub flags: u64,
    pub ret: u64,
}

/// Called before the hooked code, with the saved registers.
pub type Before = unsafe extern "C" fn(*mut Regs);
/// Called when a function whose return an [`after_stub`] took returns:
/// its `rax`, and the slot to write the real return address into.
pub type After = unsafe extern "C" fn(u64, *mut u64);

/// Whether `code` (5 bytes at address `site`) is `call target`.
pub fn is_call_to(code: &[u8], site: usize, target: usize) -> bool {
    code.len() >= 5
        && code[0] == 0xE8
        && (site as i64 + 5 + i64::from(i32::from_le_bytes([code[1], code[2], code[3], code[4]]))) as usize == target
}

/// The thunk: saves, calls `before`, restores, runs `replaced`, jumps to
/// `resume`. Position independent.
fn before_thunk(before: usize, replaced: &[u8], resume: usize) -> Vec<u8> {
    let mut c = vec![0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53];
    c.extend([0x48, 0x81, 0xEC, 0x88, 0, 0, 0]); // sub rsp, 0x88
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+..], xmmN
    }
    c.extend([0x48, 0x8D, 0x8C, 0x24, 0x88, 0, 0, 0]); // lea rcx, [rsp+0x88]: the saved registers
    c.extend([0x48, 0xB8]);
    c.extend((before as u64).to_le_bytes()); // mov rax, before
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu xmmN, [rsp+..]
    }
    c.extend([0x48, 0x81, 0xC4, 0x88, 0, 0, 0]); // add rsp, 0x88
    c.extend([0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, 0x9D]);
    c.extend(replaced);
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    c.extend((resume as u64).to_le_bytes());
    c
}

/// The stub a function returns to when a [`Before`] routine took its
/// return ([`after_stub`]).
fn after_code(after: usize) -> Vec<u8> {
    let mut c = vec![0x48, 0x83, 0xEC, 0x08, 0x50, 0x48, 0x83, 0xEC, 0x30]; // sub rsp,8; push rax; sub rsp,0x30
    c.extend([0xF3, 0x0F, 0x7F, 0x44, 0x24, 0x20]); // movdqu [rsp+0x20], xmm0
    c.extend([0x48, 0x89, 0xC1, 0x48, 0x8D, 0x54, 0x24, 0x38]); // mov rcx, rax; lea rdx, [rsp+0x38]
    c.extend([0x48, 0xB8]);
    c.extend((after as u64).to_le_bytes());
    c.extend([0xFF, 0xD0]); // call rax
    c.extend([0xF3, 0x0F, 0x6F, 0x44, 0x24, 0x20]); // movdqu xmm0, [rsp+0x20]
    c.extend([0x48, 0x83, 0xC4, 0x30, 0x58, 0xC3]); // add rsp,0x30; pop rax; ret
    c
}

/// Our code on a fresh page near `near_to`, made executable.
fn place(near_to: usize, code: &[u8]) -> Result<usize> {
    if code.len() > 4096 {
        bail!("hook thunk too large");
    }
    let page = crate::tls::near(near_to, 0)?;
    // SAFETY: a fresh writable page of ours, 4096 bytes.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len()) };
    let mut old = 0;
    // SAFETY: our page.
    if unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READ, &mut old) } == 0 {
        bail!("VirtualProtect(hook thunk) failed: {}", std::io::Error::last_os_error());
    }
    Ok(page as usize)
}

/// Writes `bytes` over the code at `at`.
///
/// # Safety
/// `at..at + bytes.len()` is mapped code no thread is running.
unsafe fn write_code(at: usize, bytes: &[u8]) -> Result<()> {
    let mut old = 0;
    // SAFETY: the caller's range.
    if unsafe { VirtualProtect(at as _, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        bail!("VirtualProtect(code) failed: {}", std::io::Error::last_os_error());
    }
    // SAFETY: writable now; see the caller's promise.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as _, bytes.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as _, bytes.len());
    }
    Ok(())
}

fn rel32(from_end: usize, to: usize) -> Result<[u8; 4]> {
    let rel = to as i64 - from_end as i64;
    match i32::try_from(rel) {
        Ok(r) => Ok(r.to_le_bytes()),
        Err(_) => bail!("hook thunk out of rel32 reach"),
    }
}

/// Redirects the `call target` at `site` to a thunk that runs `before`,
/// then `target`. Refuses (and changes nothing) unless the 5 bytes there
/// are that call.
///
/// # Safety
/// `site` is mapped title code that no thread runs yet.
pub unsafe fn redirect_call(site: usize, target: usize, before: Before) -> Result<()> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    if !is_call_to(found, site, target) {
        bail!("bytes at {site:#x} are {found:02x?}, not a call to {target:#x}");
    }
    let thunk = place(site, &before_thunk(before as usize, &[], target))?;
    let mut call = vec![0xE8];
    call.extend(rel32(site + 5, thunk)?);
    // SAFETY: the caller's promise.
    unsafe { write_code(site, &call) }
}

/// Redirects the `call rel32` at `site` to a thunk that runs `before`,
/// then whatever target the call currently reaches. Returns `Ok(existing)`
/// so callers can log when chaining in front of another mod's hook.
/// Refuses (and changes nothing) unless the byte at `site` is `0xE8`.
///
/// # Safety
/// `site` is mapped title code that no thread runs yet.
pub unsafe fn redirect_call_chain(site: usize, before: Before) -> Result<usize> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    if found[0] != 0xE8 {
        bail!("bytes at {site:#x} are {found:02x?}, not a relative call (E8 rel32)");
    }
    let rel = i32::from_le_bytes([found[1], found[2], found[3], found[4]]);
    let existing = (site + 5).wrapping_add_signed(rel as isize);
    let thunk = place(site, &before_thunk(before as usize, &[], existing))?;
    let mut call = vec![0xE8];
    call.extend(rel32(site + 5, thunk)?);
    // SAFETY: the caller's promise.
    unsafe { write_code(site, &call)? };
    Ok(existing)
}

/// Replaces the 5-byte `E9 rel32` jump at `site` with a jump through an
/// absolute relay straight to `to`, preserving registers, arguments, stack
/// and return address so `to` can tail-call the previous target. Refuses
/// (and changes nothing) unless the byte at `site` is `0xE9`.
///
/// # Safety
/// `site` is mapped title code that no thread runs yet, and `to` matches the
/// hooked function's calling convention and signature.
pub unsafe fn redirect_jmp_chain(site: usize, to: usize) -> Result<()> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    if found[0] != 0xE9 {
        bail!("bytes at {site:#x} are {found:02x?}, not a relative jump (E9 rel32)");
    }
    let mut relay = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    relay[6..14].copy_from_slice(&(to as u64).to_le_bytes());
    let thunk = place(site, &relay)?;
    let mut jump = vec![0xE9];
    jump.extend(rel32(site + 5, thunk)?);
    // SAFETY: the caller's promise.
    unsafe { write_code(site, &jump) }
}

/// Turns the function entry at `entry`, whose first bytes must be
/// `prologue` (whole instructions, position independent, at least 5
/// bytes), into a jump to a thunk that runs `before`, then the prologue,
/// then the function from `entry + prologue.len()`. Refuses (and changes
/// nothing) if the bytes differ.
///
/// # Safety
/// `entry` is mapped title code that no thread runs yet, and no code jumps
/// into the middle of the prologue.
pub unsafe fn hook_entry(entry: usize, prologue: &[u8], before: Before) -> Result<()> {
    if prologue.len() < 5 {
        bail!("a prologue of {} bytes has no room for a jump", prologue.len());
    }
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(entry as *const u8, prologue.len()) };
    if found != prologue {
        bail!("bytes at {entry:#x} are {found:02x?}, expected {prologue:02x?}");
    }
    let thunk = place(entry, &before_thunk(before as usize, prologue, entry + prologue.len()))?;
    let mut jump = vec![0xE9];
    jump.extend(rel32(entry + 5, thunk)?);
    jump.resize(prologue.len(), 0x90);
    // SAFETY: the caller's promise.
    unsafe { write_code(entry, &jump) }
}

/// Chains `before` in front of an entry that has already been hooked with a
/// jump by an earlier proxy or mod (supports both 5-byte `E9 rel32` and
/// 14-byte `FF 25 00 00 00 00 <abs64>` used by VISE / MinHook).
///
/// # Safety
/// `entry` is mapped executable code that no thread runs yet, and holds
/// at least 14 readable bytes. Unsupported entries are left untouched.
pub unsafe fn hook_existing_jmp(entry: usize, before: Before) -> Result<()> {
    // SAFETY: the caller's mapped code (14 bytes for the RIP-relative indirect jmp form).
    let found = unsafe { std::slice::from_raw_parts(entry as *const u8, 14) };
    if found[0] == 0xE9 {
        let rel = i32::from_le_bytes([found[1], found[2], found[3], found[4]]);
        let existing_target = (entry + 5).wrapping_add_signed(rel as isize);
        let thunk = place(entry, &before_thunk(before as usize, &[], existing_target))?;
        let mut jump = vec![0xE9];
        jump.extend(rel32(entry + 5, thunk)?);
        // SAFETY: the caller's promise.
        unsafe { write_code(entry, &jump) }
    } else if found[..6] == [0xFF, 0x25, 0x00, 0x00, 0x00, 0x00] {
        let existing_target = u64::from_le_bytes(found[6..14].try_into().unwrap()) as usize;
        let thunk = place(entry, &before_thunk(before as usize, &[], existing_target))?;
        let target_bytes = (thunk as u64).to_le_bytes();
        // Overwrite only the 8-byte pointer operand at entry + 6, preserving FF 25 00 00 00 00.
        // SAFETY: the caller's promise.
        unsafe { write_code(entry + 6, &target_bytes) }
    } else {
        bail!("bytes at {entry:#x} are {:02x?}, not a chainable jmp (E9 rel32 or FF 25 abs64)", &found[..14]);
    }
}

/// Writes `new` over the code at `at` if the bytes there are `expected`
/// (refuses, changing nothing, otherwise; the error names what is there).
///
/// # Safety
/// `at` is mapped title code that no thread runs yet.
pub unsafe fn patch_bytes(at: usize, expected: &[u8], new: &[u8]) -> Result<()> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) };
    if found != expected {
        bail!("bytes at {at:#x} are {found:02x?}, expected {expected:02x?}");
    }
    // SAFETY: the caller's promise.
    unsafe { write_code(at, new) }
}

/// The address of a stub that calls `after` (see the module); one per
/// routine, made once.
pub fn after_stub(after: After) -> Result<usize> {
    static MADE: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
    static NEAR: AtomicUsize = AtomicUsize::new(0);
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, stub)) = made.iter().find(|m| m.0 == after as usize) {
        return Ok(stub);
    }
    // Anywhere does: the stub is reached by a return, not a rel32.
    let near_to = match NEAR.load(Ordering::Relaxed) {
        0 => after as usize,
        n => n,
    };
    let stub = place(near_to, &after_code(after as usize))?;
    NEAR.store(stub, Ordering::Relaxed);
    made.push((after as usize, stub));
    Ok(stub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    static ORDER: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" fn first_before(_regs: *mut Regs) {
        ORDER.fetch_add(10, Ordering::SeqCst);
    }

    unsafe extern "C" fn existing_target() -> u64 {
        ORDER.store(ORDER.load(Ordering::SeqCst) * 10 + 1, Ordering::SeqCst);
        42
    }

    #[test]
    fn hook_existing_jmp_chains_e9_rel32_and_ff25_abs64() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree, MEM_RELEASE};
        // SAFETY: allocate a small RWX buffer to simulate a patched entry.
        let buf = unsafe { VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        assert_ne!(buf, 0);
        let cleanup = || unsafe {
            let _ = VirtualFree(buf as _, 0, MEM_RELEASE);
        };

        // Case 1: FF 25 00 00 00 00 <abs64> (VISE / MinHook style).
        let entry_abs = buf;
        let target_addr = existing_target as *const () as usize as u64;
        unsafe {
            let p = entry_abs as *mut u8;
            p.copy_from_nonoverlapping([0xFF, 0x25, 0x00, 0x00, 0x00, 0x00].as_ptr(), 6);
            p.add(6).copy_from_nonoverlapping(target_addr.to_le_bytes().as_ptr(), 8);
            hook_existing_jmp(entry_abs, first_before).unwrap();
            ORDER.store(0, Ordering::SeqCst);
            let f: extern "system" fn() -> u64 = std::mem::transmute(entry_abs);
            assert_eq!(f(), 42);
            assert_eq!(ORDER.load(Ordering::SeqCst), 101);
        }

        // Case 2: E9 rel32 (relative jump to a nearby relay holding FF 25 abs64).
        let entry_rel = buf + 64;
        let relay = buf + 128;
        unsafe {
            let r = relay as *mut u8;
            r.copy_from_nonoverlapping([0xFF, 0x25, 0x00, 0x00, 0x00, 0x00].as_ptr(), 6);
            r.add(6).copy_from_nonoverlapping(target_addr.to_le_bytes().as_ptr(), 8);
            let p = entry_rel as *mut u8;
            let rel = (relay as i64 - (entry_rel + 5) as i64) as i32;
            p.write(0xE9);
            p.add(1).copy_from_nonoverlapping(rel.to_le_bytes().as_ptr(), 4);
            hook_existing_jmp(entry_rel, first_before).unwrap();
            ORDER.store(0, Ordering::SeqCst);
            let f: extern "system" fn() -> u64 = std::mem::transmute(entry_rel);
            assert_eq!(f(), 42);
            assert_eq!(ORDER.load(Ordering::SeqCst), 101);
        }

        // Case 3: unrecognized bytes are refused cleanly.
        let entry_bad = buf + 256;
        unsafe {
            (entry_bad as *mut u8).write_bytes(0x90, 16);
            assert!(hook_existing_jmp(entry_bad, first_before).is_err());
        }
        cleanup();
    }

    #[test]
    fn redirect_call_chain_wraps_existing_e8_target() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: allocate an RWX page within rel32 reach of `existing_target` (we place a relay on the page if needed).
        let buf = unsafe { VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        assert_ne!(buf, 0);
        let site = buf;
        let relay = buf + 64;
        let target_addr = existing_target as *const () as usize as u64;
        unsafe {
            // relay: FF 25 00 00 00 00 <abs64 existing_target>
            let r = relay as *mut u8;
            r.copy_from_nonoverlapping([0xFF, 0x25, 0x00, 0x00, 0x00, 0x00].as_ptr(), 6);
            r.add(6).copy_from_nonoverlapping(target_addr.to_le_bytes().as_ptr(), 8);
            // site: E8 <rel32 to relay>; C3 (ret)
            let p = site as *mut u8;
            let rel = (relay as i64 - (site + 5) as i64) as i32;
            p.write(0xE8);
            p.add(1).copy_from_nonoverlapping(rel.to_le_bytes().as_ptr(), 4);
            p.add(5).write(0xC3);

            let prev = redirect_call_chain(site, first_before).unwrap();
            assert_eq!(prev, relay);
            ORDER.store(0, Ordering::SeqCst);
            let f: extern "system" fn() -> u64 = std::mem::transmute(site);
            assert_eq!(f(), 42);
            assert_eq!(ORDER.load(Ordering::SeqCst), 101);

            // Non-call bytes are rejected cleanly.
            let bad = buf + 128;
            (bad as *mut u8).write_bytes(0x90, 8);
            assert!(redirect_call_chain(bad, first_before).is_err());

            let _ = VirtualFree(buf as _, 0, MEM_RELEASE);
        }
    }

    static JMP_CHAIN_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
    static JMP_CHAIN_SEEN: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn jmp_chain_target(a: usize, b: usize) -> u8 {
        (a.wrapping_add(b)) as u8
    }

    unsafe extern "system" fn jmp_chain_hook(a: usize, b: usize) -> u8 {
        JMP_CHAIN_SEEN.store(a ^ (b << 8), Ordering::SeqCst);
        let original = JMP_CHAIN_ORIGINAL.load(Ordering::Acquire);
        unsafe { std::mem::transmute::<usize, unsafe extern "system" fn(usize, usize) -> u8>(original)(a, b) }
    }

    #[test]
    fn redirect_jmp_chain_replaces_e9_and_forwards_args() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        let buf = unsafe { VirtualAlloc(std::ptr::null(), 4096, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        assert_ne!(buf, 0);
        let site = buf;
        let relay = buf + 64;
        let target_addr = jmp_chain_target as *const () as usize as u64;
        unsafe {
            let r = relay as *mut u8;
            r.copy_from_nonoverlapping([0xFF, 0x25, 0x00, 0x00, 0x00, 0x00].as_ptr(), 6);
            r.add(6).copy_from_nonoverlapping(target_addr.to_le_bytes().as_ptr(), 8);
            let p = site as *mut u8;
            let rel = (relay as i64 - (site + 5) as i64) as i32;
            p.write(0xE9);
            p.add(1).copy_from_nonoverlapping(rel.to_le_bytes().as_ptr(), 4);
            p.add(5).write(0xCC);

            JMP_CHAIN_ORIGINAL.store(relay, Ordering::Release);
            JMP_CHAIN_SEEN.store(0, Ordering::SeqCst);
            redirect_jmp_chain(site, jmp_chain_hook as *const () as usize).unwrap();
            let f: unsafe extern "system" fn(usize, usize) -> u8 = std::mem::transmute(site);
            assert_eq!(f(17, 25), 42);
            assert_eq!(JMP_CHAIN_SEEN.load(Ordering::SeqCst), 17 ^ (25 << 8));

            let bad = buf + 128;
            (bad as *mut u8).write_bytes(0x90, 8);
            assert!(redirect_jmp_chain(bad, jmp_chain_hook as *const () as usize).is_err());

            let _ = VirtualFree(buf as _, 0, MEM_RELEASE);
        }
    }
}
