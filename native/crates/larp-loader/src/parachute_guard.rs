//! Recovery for the Series X 1.0.2.1 parachute stage, on unless `LARP_PARACHUTE_GUARD=0`.
//! The stage can clear its optional object before one unchecked virtual call.
//! And for a script that reads an entry of a list it has none of (`+0x3de39f1`), which goes on with nought, unless `LARP_SCRIPT_GUARD=0`: as in
//! Classic, which has it from Darner (`e9f9f3601c`, trustno1-coder, GPL-3.0-or-later) by way of vodka-continued (`2bfc261`).
//! Other exceptions continue through the ordinary crash diagnostics.

use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_RECORD, ReadProcessMemory, WriteProcessMemory,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const TITLE_HASH: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
const FAULT_RVA: usize = 0x3de5cea;
const DISPATCH_RVA: usize = 0x3de5e47;
const FAULT_CODE: [u8; 9] = [0x49, 0x8b, 0x3f, 0x48, 0x89, 0xf9, 0xc5, 0xf8, 0x77];
const DISPATCH_CODE: [u8; 12] = [
    0x4c, 0x8d, 0x25, 0xb2, 0xda, 0x76, 0x02, 0xe9, 0xd2, 0x37, 0, 0,
];

/// `cmp edx, [rax + 8]; jae +0x11; imul edx, [rax + 16]`: list length read for an entry.
const LIST_RVA: usize = 0x3de_39f1;
const LIST_CODE: [u8; 9] = [0x3b, 0x50, 0x08, 0x73, 0x11, 0x0f, 0xaf, 0x50, 0x10];
/// Where the interpreter goes on after an entry: `add qword ptr [r13], -8; jmp`.
const AFTER_LIST_RVA: usize = 0x3de_82f7;
const AFTER_LIST_CODE: [u8; 10] = [0x49, 0x83, 0x45, 0, 0xf8, 0xe9, 0x24, 0x13, 0, 0];

const PROGRAM_ID: u32 = 0x3f825ed2;
const NEXT_PC: usize = 0x1d31e;
const NEXT_CODE: [u8; 8] = [0x20, 0xa6, 0xc7, 0x7a, 0x08, 0xb2, 0xc9, 0xbd];
const SUBJECT: usize = 0x863939b8;
const METHOD_TYPE: u64 = 0x82a6;
const METHOD_SLOT: u64 = 40;
const ARG_COUNT: usize = 3;
const SLOT_BYTES: usize = size_of::<u64>();

static TITLE_BASE: AtomicUsize = AtomicUsize::new(0);
static LIST_BASE: AtomicUsize = AtomicUsize::new(0);

/// Enables the diagnostic recovery for one mapped Series X 1.0.2.1 image.
/// Call before running title code, with the original title hash and mapped base.
pub fn enable_parachute_guard(hash: &str, base: usize) -> bool {
    let enabled = hash == TITLE_HASH && matches_image(base);
    TITLE_BASE.store(if enabled { base } else { 0 }, Ordering::Relaxed);
    enabled
}

/// Enables recovery for reads of entries from a missing (null) script list on Series X 1.0.2.1.
pub fn enable_script_list_guard(hash: &str, base: usize) -> bool {
    let enabled = hash == TITLE_HASH && matches_list_image(base);
    LIST_BASE.store(if enabled { base } else { 0 }, Ordering::Relaxed);
    enabled
}

fn matches_image(base: usize) -> bool {
    base != 0
        && base.checked_add(FAULT_RVA).and_then(read) == Some(FAULT_CODE)
        && base.checked_add(DISPATCH_RVA).and_then(read) == Some(DISPATCH_CODE)
}

fn matches_list_image(base: usize) -> bool {
    base != 0
        && base.checked_add(LIST_RVA).and_then(read) == Some(LIST_CODE)
        && base.checked_add(AFTER_LIST_RVA).and_then(read) == Some(AFTER_LIST_CODE)
}

fn read<const N: usize>(address: usize) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    let mut copied = 0;
    // SAFETY: the OS checks the source range. The destination is a live N-byte array.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            bytes.as_mut_ptr().cast(),
            N,
            &mut copied,
        )
    };
    (ok != 0 && copied == N).then_some(bytes)
}

fn word(base: usize, offset: usize) -> Option<usize> {
    Some(usize::from_le_bytes(read(base.checked_add(offset)?)?))
}

fn matched_call(ctx: &CONTEXT) -> Option<(usize, usize)> {
    let program = word(ctx.Rsp as usize, 0x50)?;
    let vm = word(ctx.Rsp as usize, 0x58)?;
    let stack_pointer = vm.checked_add(0x90)?;
    if stack_pointer != ctx.R13 as usize
        || !stack_pointer.is_multiple_of(SLOT_BYTES)
        || read::<4>(program.checked_add(0x10)?)? != PROGRAM_ID.to_le_bytes()
    {
        return None;
    }
    let code = word(program, 0xe8)?;
    let pc = code.checked_add(NEXT_PC)?;
    let frame = word(vm, 0x48)?;
    if pc != ctx.Rsi as usize || word(frame, 0)? != pc || read::<8>(pc)? != NEXT_CODE {
        return None;
    }
    let top = word(stack_pointer, 0)?;
    let args = top.checked_sub(ARG_COUNT * SLOT_BYTES)?;
    if !args.is_multiple_of(SLOT_BYTES)
        || word(args, 0)? != 0
        || word(args, SLOT_BYTES)? != SUBJECT
        || word(args, 2 * SLOT_BYTES)? != 1
    {
        return None;
    }
    // The zero receiver is already the false result consumed by the next branch.
    Some((vm, args + SLOT_BYTES))
}

pub(crate) fn recover(fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    let list_base = LIST_BASE.load(Ordering::Relaxed);
    if list_base != 0 && recover_list(list_base, fault, ctx) {
        return true;
    }
    let base = TITLE_BASE.load(Ordering::Relaxed);
    if base == 0 {
        return false;
    }
    recover_for(base, fault, ctx)
}

fn recover_list(base: usize, fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    if fault.ExceptionCode != EXCEPTION_ACCESS_VIOLATION
        || fault.ExceptionFlags != 0
        || fault.NumberParameters != 2
        || fault.ExceptionInformation[..2] != [0, 8]
        || ctx.Rax != 0
        || base.checked_add(LIST_RVA) != Some(ctx.Rip as usize)
        || fault.ExceptionAddress as usize != ctx.Rip as usize
        || !matches_list_image(base)
    {
        return false;
    }
    let place = ctx.Rcx as usize;
    if word(ctx.R13 as usize, 0) != place.checked_add(2 * SLOT_BYTES) || word(place, 0) != Some(0) {
        return false;
    }
    let program = word(ctx.Rsp as usize, 0x50);
    let script = program.and_then(|p| read(p.checked_add(0x10)?)).map_or(0, u32::from_le_bytes);
    let at = program.and_then(|p| (ctx.Rsi as usize).checked_sub(word(p, 0xe8)?)).unwrap_or(0);
    ctx.Rip = (base + AFTER_LIST_RVA) as u64;
    static SEEN: std::sync::Mutex<Vec<(u32, usize)>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.contains(&(script, at)) {
        seen.push((script, at));
        tracing::warn!(
            "script {script:#010x}: entry {} read at {at:#x} of a missing list, answered 0 (LARP_SCRIPT_GUARD)",
            ctx.Rdx as u32
        );
    }
    true
}

fn recover_for(base: usize, fault: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    if fault.ExceptionCode != EXCEPTION_ACCESS_VIOLATION
        || fault.ExceptionFlags != 0
        || fault.NumberParameters != 2
        || fault.ExceptionInformation[..2] != [0, 0]
        || base.checked_add(FAULT_RVA) != Some(ctx.Rip as usize)
        || fault.ExceptionAddress as usize != ctx.Rip as usize
        || ctx.R15 != 0
        || ctx.R14 != ARG_COUNT as u64
        || ctx.Rbx != METHOD_TYPE
        || ctx.Rbp != METHOD_SLOT
        || !matches_image(base)
    {
        return false;
    }
    let Some((vm, top)) = matched_call(ctx) else {
        return false;
    };

    let mut copied = 0;
    // SAFETY: the OS checks the destination. matched_call verified that it is the
    // faulting VM's stack pointer. The write only drops the two remaining args.
    let ok = unsafe {
        WriteProcessMemory(
            GetCurrentProcess(),
            ctx.R13 as *mut _,
            (&top as *const usize).cast(),
            SLOT_BYTES,
            &mut copied,
        )
    };
    if ok == 0 || copied != SLOT_BYTES {
        return false;
    }

    // Resume the interpreter at its post-call dispatch. The script already
    // defines the false branch, which handles the unavailable optional object.
    ctx.Rbp = vm as u64;
    ctx.Rdi = (ARG_COUNT * SLOT_BYTES) as u64;
    ctx.Rip = (base + DISPATCH_RVA) as u64;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovers_only_the_captured_parachute_call() {
        let offset = DISPATCH_RVA - FAULT_RVA;
        let mut image = vec![0u8; offset + DISPATCH_CODE.len()];
        image[..FAULT_CODE.len()].copy_from_slice(&FAULT_CODE);
        image[offset..].copy_from_slice(&DISPATCH_CODE);
        let base = image.as_ptr() as usize - FAULT_RVA;
        assert!(!enable_parachute_guard("other image", base));
        assert!(!enable_parachute_guard(TITLE_HASH, usize::MAX));
        assert!(matches_image(base));
        let mut code = vec![0; NEXT_PC + NEXT_CODE.len()];
        code[NEXT_PC..].copy_from_slice(&NEXT_CODE);
        let pc = code.as_ptr() as usize + NEXT_PC;
        let mut program = [0usize; 30];
        program[0x10 / SLOT_BYTES] = PROGRAM_ID as usize;
        program[0xe8 / SLOT_BYTES] = code.as_ptr() as usize;
        let mut vm = [0usize; 19];
        let mut stack = [123usize, 0, SUBJECT, 1];
        let stack_top = stack.as_mut_ptr().wrapping_add(stack.len()) as usize;
        vm[0x48 / SLOT_BYTES] = &pc as *const usize as usize;
        vm[0x90 / SLOT_BYTES] = stack_top;
        let mut frame = [0usize; 12];
        frame[0x50 / SLOT_BYTES] = program.as_ptr() as usize;
        frame[0x58 / SLOT_BYTES] = vm.as_ptr() as usize;

        // SAFETY: the Windows structs contain integral fields, pointers and byte arrays.
        let mut ctx: CONTEXT = unsafe { std::mem::zeroed() };
        let mut fault: EXCEPTION_RECORD = unsafe { std::mem::zeroed() };
        ctx.Rip = (base + FAULT_RVA) as u64;
        ctx.Rsp = frame.as_ptr() as u64;
        ctx.R13 = vm.as_mut_ptr().wrapping_add(0x90 / SLOT_BYTES) as u64;
        ctx.R14 = ARG_COUNT as u64;
        ctx.Rsi = pc as u64;
        ctx.Rbx = METHOD_TYPE;
        ctx.Rbp = METHOD_SLOT;
        fault.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
        fault.ExceptionAddress = ctx.Rip as *mut _;
        fault.NumberParameters = 2;

        image[offset] ^= 1;
        assert!(!recover_for(base, &fault, &mut ctx));
        image[offset] ^= 1;
        image[0] ^= 1;
        assert!(!recover_for(base, &fault, &mut ctx));
        image[0] ^= 1;
        fault.ExceptionFlags = 1;
        assert!(!recover_for(base, &fault, &mut ctx));
        fault.ExceptionFlags = 0;
        ctx.R15 = 1;
        assert!(!recover_for(base, &fault, &mut ctx));
        ctx.R15 = 0;
        ctx.Rsi += 1;
        assert!(!recover_for(base, &fault, &mut ctx));
        ctx.Rsi -= 1;
        fault.ExceptionInformation[0] = 1;
        assert!(!recover_for(base, &fault, &mut ctx));
        fault.ExceptionInformation[0] = 0;
        program[0x10 / SLOT_BYTES] ^= 1;
        assert!(!recover_for(base, &fault, &mut ctx));
        program[0x10 / SLOT_BYTES] ^= 1;
        stack[2] ^= 1;
        assert!(!recover_for(base, &fault, &mut ctx));
        stack[2] ^= 1;
        code[NEXT_PC] ^= 1;
        assert!(!recover_for(base, &fault, &mut ctx));
        code[NEXT_PC] ^= 1;
        assert_eq!(program[0x10 / SLOT_BYTES], PROGRAM_ID as usize);
        assert_eq!(vm[0x90 / SLOT_BYTES], stack_top);

        assert!(enable_parachute_guard(TITLE_HASH, base));
        assert!(recover(&fault, &mut ctx));
        assert!(!enable_parachute_guard(TITLE_HASH, 0));
        assert_eq!(vm[0x90 / SLOT_BYTES], stack_top - 2 * SLOT_BYTES);
        assert_eq!(ctx.Rip, (base + DISPATCH_RVA) as u64);
        assert_eq!(ctx.Rbp, vm.as_ptr() as u64);
        assert_eq!(ctx.Rdi, (ARG_COUNT * SLOT_BYTES) as u64);
        assert_eq!(ctx.Rsi, pc as u64);
        assert_eq!(stack, [123, 0, SUBJECT, 1]);
    }

    #[test]
    fn recovers_missing_script_list_entry_as_zero() {
        let gap = AFTER_LIST_RVA - LIST_RVA;
        let mut image = vec![0u8; gap + AFTER_LIST_CODE.len()];
        image[..LIST_CODE.len()].copy_from_slice(&LIST_CODE);
        image[gap..].copy_from_slice(&AFTER_LIST_CODE);
        let base = image.as_ptr() as usize - LIST_RVA;

        assert!(!enable_script_list_guard("other image", base));
        assert!(!enable_script_list_guard(TITLE_HASH, usize::MAX));
        assert!(matches_list_image(base));

        let mut stack = [7usize, 0, 3, 9];
        let top = [stack.as_ptr().wrapping_add(3) as usize];
        let mut program = [0usize; 30];
        program[0x10 / SLOT_BYTES] = 0x1234_5678;
        let mut rsp = [0usize; 12];
        rsp[0x50 / SLOT_BYTES] = program.as_ptr() as usize;

        // SAFETY: plain numbers, pointers and byte arrays.
        let (mut ctx, mut fault): (CONTEXT, EXCEPTION_RECORD) =
            unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        ctx.Rip = (base + LIST_RVA) as u64;
        ctx.Rsp = rsp.as_ptr() as u64;
        ctx.R13 = top.as_ptr() as u64;
        ctx.Rcx = stack.as_ptr().wrapping_add(1) as u64;
        ctx.Rdx = 3;
        fault.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
        fault.ExceptionAddress = ctx.Rip as *mut _;
        fault.NumberParameters = 2;

        assert!(!recover_list(base, &fault, &mut ctx));
        fault.ExceptionInformation[1] = 8;
        fault.ExceptionFlags = 1;
        assert!(!recover_list(base, &fault, &mut ctx));
        fault.ExceptionFlags = 0;
        ctx.Rax = 8;
        assert!(!recover_list(base, &fault, &mut ctx));
        ctx.Rax = 0;
        stack[1] = 1;
        std::hint::black_box(&mut stack);
        assert!(!recover_list(base, &fault, &mut ctx));
        stack[1] = 0;
        std::hint::black_box(&mut stack);
        image[gap] ^= 1;
        assert!(!recover_list(base, &fault, &mut ctx));
        image[gap] ^= 1;
        assert_eq!(ctx.Rip as usize, base + LIST_RVA);

        // When LIST_BASE is 0 (LARP_SCRIPT_GUARD=0), TITLE_BASE must not re-enable the script-list guard.
        LIST_BASE.store(0, Ordering::Relaxed);
        TITLE_BASE.store(base, Ordering::Relaxed);
        assert!(!recover(&fault, &mut ctx));
        TITLE_BASE.store(0, Ordering::Relaxed);
        assert!(enable_script_list_guard(TITLE_HASH, base));
        assert!(recover(&fault, &mut ctx));
        assert!(!enable_script_list_guard(TITLE_HASH, 0));
        assert_eq!((ctx.Rip as usize, stack), (base + AFTER_LIST_RVA, [7, 0, 3, 9]));
    }
}
