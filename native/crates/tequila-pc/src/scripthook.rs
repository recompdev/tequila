//! The title's script update, shared by the features that call its script
//! functions (build 1.0.2.1 only): the trainer (`crate::trainer`), and
//! whoever else asks for a turn ([`each_update`]). Ported from Darner's
//! `scripthook.rs`.
//!
//! An entry hook on the script update (`0x144f677a0`) takes its return; when
//! it returns, on the title's script thread, each feature's tick runs. A
//! script function is called by its RVA in 1.0.2.1 after the hash its
//! argument-count guard names was checked ([`check`]).
//!
//! (`crate::scene` has a hook of its own on `script_call`, another function,
//! for its tests only.)

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use larp_loader::callhook::{self, Regs};

/// The first 16 hex digits of build 1.0.2.1's BLAKE3 hash.
pub(crate) const BUILD_1_0_2_1: &str = "b99f876b74d4a77f";

/// The script update (`rcx` = the thread collection), and its first
/// instructions: `push r15; push r14; push rsi; push rdi; push rbp; push rbx;
/// sub rsp, 0x28`.
const UPDATE_ALL: usize = 0x4f6_77a0;
const UPDATE_ALL_PROLOGUE: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28,
];

/// A script function: its RVA in 1.0.2.1 and the hash it is known by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Native {
    pub rva: usize,
    pub hash: u64,
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Return addresses of the script updates being run on this thread.
    static RETURNS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// Whose turn comes after each update, besides the trainer's.
static OTHERS: Mutex<Vec<fn()>> = Mutex::new(Vec::new());

/// `turn` runs after each script update from now on, on the title's script thread, where script functions may be called ([`check`], then [`call`]).
/// The title runs its update on whichever of its worker threads takes it, several a frame.
pub(crate) fn each_update(turn: fn()) {
    OTHERS.lock().unwrap_or_else(PoisonError::into_inner).push(turn);
}

/// Whether the script update is hooked (its ticks run).
pub(crate) fn hooked() -> bool {
    HOOKED.load(Ordering::Acquire)
}

/// Hooks the script update of build 1.0.2.1; another build is left alone.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !cfg!(windows) || hooked() {
        return;
    }
    if !blake3_hex.to_ascii_lowercase().starts_with(BUILD_1_0_2_1) {
        tracing::info!("script update: not hooked (the script functions are known for build 1.0.2.1)");
        return;
    }
    let stub = match callhook::after_stub(updated) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!(error = %e, "script update: not hooked (after_stub failed)");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; `hook_entry` compares the prologue first,
    // and if an early proxy/mod (e.g. VISE) already jumped from the entry we
    // chain in front of its jump so trainer and Xbox impulse triggers still run.
    match unsafe { callhook::hook_entry(base + UPDATE_ALL, &UPDATE_ALL_PROLOGUE, updating) } {
        Ok(()) => {
            HOOKED.store(true, Ordering::Release);
            tracing::info!("script update: hooked");
        }
        Err(first_err) => match unsafe { callhook::hook_existing_jmp(base + UPDATE_ALL, updating) } {
            Ok(()) => {
                HOOKED.store(true, Ordering::Release);
                tracing::info!(first = %first_err, "script update: hooked (chained onto existing mod hook)");
            }
            Err(chain_err) => {
                tracing::warn!(error = %first_err, chain_error = %chain_err, "script update: not hooked");
            }
        },
    }
}

/// For tests on the program's file laid out as it is mapped, at `base`: as if the update were hooked.
#[cfg(test)]
pub(crate) fn pretend(base: usize) {
    BASE.store(base, Ordering::Release);
    HOOKED.store(true, Ordering::Release);
}

/// Whether the update begins as in 1.0.2.1.
#[cfg(test)]
pub(crate) fn begins_as_known(image: &[u8]) -> bool {
    image[UPDATE_ALL..].starts_with(&UPDATE_ALL_PROLOGUE)
}

/// The title image's base once the update is hooked (else 0).
pub(crate) fn base() -> usize {
    if hooked() { BASE.load(Ordering::Acquire) } else { 0 }
}

/// Whether every one of `natives` is where 1.0.2.1 has it (its guard names
/// its hash). False when the update is not hooked.
pub(crate) fn check(natives: &[Native]) -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 || !hooked() {
        return false;
    }
    let size = image_size(base);
    natives.iter().all(|n| {
        // SAFETY: inside the mapped image (checked in `stub_hash`).
        let found = unsafe { stub_hash(base, size, base + n.rva) };
        if found != Some(n.hash) {
            tracing::warn!(rva = format_args!("{:#x}", n.rva), hash = format_args!("{:#x}", n.hash), "script function not where 1.0.2.1 has it");
        }
        found == Some(n.hash)
    })
}

/// The hash a script function's argument-count guard names: at its start
/// `cmp dword [rcx+0x10], 0` and a `js`, whose target loads the hash with
/// `mov r64, imm64`. `None` for anything else.
///
/// # Safety
/// `[base, base + size)` is the mapped image.
pub(crate) unsafe fn stub_hash(base: usize, size: usize, at: usize) -> Option<u64> {
    let end = base + size;
    let read = |from: usize, len: usize| -> Option<&[u8]> {
        // SAFETY: bounded to the mapped image.
        (from >= base && from.checked_add(len)? <= end)
            .then(|| unsafe { std::slice::from_raw_parts(from as *const u8, len) })
    };
    let code = read(at, 64)?;
    let guard = (0..code.len() - 10).find(|&i| code[i..i + 4] == [0x83, 0x79, 0x10, 0x00])?;
    let mut target = None;
    for j in guard + 4..(guard + 16).min(code.len() - 1) {
        if code[j] == 0x78 {
            target = Some((at + j + 2).wrapping_add_signed(isize::from(code[j + 1] as i8)));
            break;
        }
        if j + 6 <= code.len() && code[j] == 0x0f && code[j + 1] == 0x88 {
            let rel = i32::from_le_bytes([code[j + 2], code[j + 3], code[j + 4], code[j + 5]]);
            target = Some((at + j + 6).wrapping_add_signed(rel as isize));
            break;
        }
    }
    let branch = read(target?, 26)?;
    (0..16)
        .find(|&j| branch[j] == 0x48 && (0xb8..=0xbf).contains(&branch[j + 1]))
        .map(|j| u64::from_le_bytes(branch[j + 2..j + 10].try_into().unwrap()))
        .filter(|&h| h != 0)
}

/// The size of the image mapped at `base`.
pub(crate) fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the
    // 64-bit optional header's `SizeOfImage` at NT headers + 0x50.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

/// The update came back with no call of it pending: where it was called from is lost.
fn return_lost() -> ! {
    let thread = std::thread::current().name().unwrap_or("?").to_owned();
    larp_loader::log_crash(&format!("the script update hook returned on thread {thread} with no call of it pending (its return address is lost); ending"));
    std::process::abort();
}

/// Before the script update: its return is taken so [`updated`] runs after it.
unsafe extern "C" fn updating(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved registers and stack return slot.
    let regs = unsafe { &mut *regs };
    RETURNS.with(|r| r.borrow_mut().push(regs.ret));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

unsafe extern "C" fn updated(_rax: u64, slot: *mut u64) {
    let Some(ret) = RETURNS.with(|r| r.borrow_mut().pop()) else {
        return_lost();
    };
    // SAFETY: the after stub's return-address slot on the stack.
    unsafe { *slot = ret };
    let _ = std::panic::catch_unwind(crate::trainer::tick);
    // (Copied out: a turn may ask for another.)
    let others = OTHERS.lock().unwrap_or_else(PoisonError::into_inner).clone();
    for turn in others {
        let _ = std::panic::catch_unwind(turn);
    }
}

/// The call context script functions take: argument and return slots, and
/// the argument count the guard checks (+0x10).
#[repr(C, align(16))]
struct Context {
    args_at: *mut u64,
    ret_at: *mut u64,
    count: i32,
    reserved: u32,
    _pad: u64,
    args: [u64; 32],
    ret: [u64; 4],
}

const _: () = {
    assert!(std::mem::offset_of!(Context, count) == 0x10);
    assert!(std::mem::offset_of!(Context, args) == 0x20);
    assert!(std::mem::offset_of!(Context, ret) == 0x120);
};

/// Calls `native` with `args` (16-byte handles take two slots) and returns
/// its return slots.
///
/// # Safety
/// On the title's script thread, in a tick, with `native` passed by [`check`].
pub(crate) unsafe fn call(native: Native, args: &[u64]) -> [u64; 4] {
    let mut c = Context {
        args_at: std::ptr::null_mut(),
        ret_at: std::ptr::null_mut(),
        count: args.len().min(32) as i32,
        reserved: 0,
        _pad: 0,
        args: [0; 32],
        ret: [0; 4],
    };
    let n = args.len().min(32);
    c.args[..n].copy_from_slice(&args[..n]);
    c.args_at = c.args.as_mut_ptr();
    c.ret_at = c.ret.as_mut_ptr();
    let handler: extern "system" fn(*mut Context) =
        // SAFETY: a script function's entry, checked by its hash.
        unsafe { std::mem::transmute(BASE.load(Ordering::Acquire) + native.rva) };
    handler(&mut c);
    c.ret
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guard_stub_names_its_hash() {
        // cmp dword [rcx+0x10], 0; js +2; ret; ret; mov rax, imm64
        let mut code = vec![0x83, 0x79, 0x10, 0x00, 0x78, 0x02, 0xc3, 0xc3, 0x48, 0xb8];
        code.extend(0x1122_3344_5566_7788u64.to_le_bytes());
        code.resize(128, 0xcc);
        let base = code.as_ptr() as usize;
        // SAFETY: the buffer is the "image".
        assert_eq!(unsafe { stub_hash(base, code.len(), base) }, Some(0x1122_3344_5566_7788));
        // SAFETY: as above; a plain return has no guard.
        let other = vec![0xc3u8; 128];
        let b = other.as_ptr() as usize;
        assert_eq!(unsafe { stub_hash(b, other.len(), b) }, None);
    }
}
