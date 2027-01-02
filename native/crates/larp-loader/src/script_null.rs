//! A script's method call on an object that is gone (build 1.0.2.1), answered "no" instead of
//! ending the game. On by default, `LARP_SCRIPT_NULL=0` leaves the crash.
//!
//! The title's script interpreter reads a called object's class at `+0x3de5cea` without looking
//! whether there is an object. Mission scripts whose object is gone by then end the game there
//! (three scripts seen, each at the same place of its script every time). Where the
//! script's next step tests the call's answer, a call without an object is given the answer 0: the
//! arguments are taken off the script's stack but for the first slot, which is the missing object
//! itself and so already 0, and the interpreter goes on as after any call. The script then takes the
//! way it has for "no". A call whose answer is not tested at once is left alone: whether it has an
//! answer at all is not known there, and a stack off by one would do harm later.
//!
//! The place, the stack's layout and the way back in are those of Vodka 0.8.1's guard for one such
//! call (`parachute_guard.rs`, GPL-3.0-or-later); the reading of the next steps is Darner's
//! (`darner-loader` `script_null.rs`, GPL-3.0-or-later).

use crate::crash::diagnostic_read;
use std::fmt;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};
use windows_sys::Win32::Foundation::EXCEPTION_ACCESS_VIOLATION;
use windows_sys::Win32::System::Diagnostics::Debug::{CONTEXT, EXCEPTION_RECORD, WriteProcessMemory};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// `mov rdi, [r15] ; mov rcx, rdi ; vzeroupper`: the object's class read.
const READ: (usize, [u8; 9]) = (0x3de_5cea, [0x49, 0x8b, 0x3f, 0x48, 0x89, 0xf9, 0xc5, 0xf8, 0x77]);
/// Where the interpreter goes on after a call: `lea r12, [the steps' table] ; jmp`.
const GO_ON: (usize, [u8; 12]) = (0x3de_5e47, [0x4c, 0x8d, 0x25, 0xb2, 0xda, 0x76, 0x02, 0xe9, 0xd2, 0x37, 0, 0]);
/// The most arguments a call may have here (the count is a byte of the step).
const MOST_ARGS: u64 = 255;

fn read<const N: usize>(at: usize) -> Option<[u8; N]> {
    let mut b = [0; N];
    diagnostic_read(at, &mut b).then_some(b)
}

fn word(base: usize, offset: usize) -> Option<usize> {
    Some(usize::from_le_bytes(read(base.checked_add(offset)?)?))
}

/// The number of the step whose two bytes are `b`, as the interpreter finds it (`+0x3de2671`).
fn step(b: [u8; 2]) -> u16 {
    u16::from_le_bytes(b).wrapping_mul(0x3315)
}

/// Whether the steps at `next` test the one answer of the call before them: a jump on the top of
/// the stack (`0x9f` to `0xa4`), or a small number pushed (`0x21` to `0x2b`, no operands) and a
/// jump on the two compared (`0xa5` to `0xb5`).
fn tests_the_answer(next: [u8; 4]) -> bool {
    match step([next[0], next[1]]) {
        0x9f..=0xa4 => true,
        0x21..=0x2b => (0xa5..=0xb5).contains(&step([next[2], next[3]])),
        _ => false,
    }
}

/// Whether `LARP_SCRIPT_NULL` (its value) leaves the crash.
fn off(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "0")
}

/// Where the title is mapped; nought: such a call is left to crash.
static TITLE: AtomicUsize = AtomicUsize::new(0);

/// Lock-free VEH counters: `[answered_calls, untested_calls]`.
static COUNTS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
const C_CALL: usize = 0;
const C_UNTESTED: usize = 1;

/// Last site metadata, written lock-free from the VEH.
static LAST_SCRIPT: AtomicU32 = AtomicU32::new(0);
static LAST_AT: AtomicUsize = AtomicUsize::new(0);

#[inline]
fn record_site(kind: usize, script: u32, at: usize) -> u64 {
    LAST_SCRIPT.store(script, Relaxed);
    LAST_AT.store(at, Relaxed);
    COUNTS[kind].fetch_add(1, Relaxed) + 1
}

/// Snapshot of recovery counts for crash reports or normal-thread polling.
pub(crate) struct Counts([u64; 2]);

/// The counts for a crash report, if the guard is on. No lock and no allocation.
pub(crate) fn counts() -> Option<Counts> {
    (TITLE.load(Relaxed) != 0).then(snapshot)
}

fn snapshot() -> Counts {
    Counts(std::array::from_fn(|i| COUNTS[i].load(Relaxed)))
}

impl fmt::Display for Counts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [calls, untested] = self.0;
        let script = LAST_SCRIPT.load(Relaxed);
        let at = LAST_AT.load(Relaxed);
        write!(
            f,
            "script null guard: calls={calls}, untested={untested} (last script {script:#010x} at {at:#x})"
        )
    }
}

fn take_notice(said: &[AtomicU64; 2], counts: &Counts) -> Option<String> {
    let new = |(s, &n): (&AtomicU64, &u64)| {
        let prev = s.load(Relaxed);
        n > prev && (prev < 8 || n >= 2 * prev)
    };
    if !said.iter().zip(&counts.0).any(new) {
        return None;
    }
    for (s, &n) in said.iter().zip(&counts.0) {
        s.store(n, Relaxed);
    }
    Some(counts.to_string())
}

/// Normal-thread notice poller: emits on each of the first eight occurrences
/// of any kind, then on each doubling, with zero locks or allocations in VEH.
pub fn script_null_notice() -> Option<String> {
    static SAID: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
    let counts = snapshot();
    take_notice(&SAID, &counts)
}

/// Has such calls answered in the title mapped at `base`, the build these places are of; whether it does.
pub fn answer_gone_objects(base: usize) -> bool {
    let on = !off(std::env::var_os("LARP_SCRIPT_NULL").as_deref()) && read(base + READ.0) == Some(READ.1) && read(base + GO_ON.0) == Some(GO_ON.1);
    TITLE.store(if on { base } else { 0 }, Relaxed);
    on
}

/// Answers such a call and lets the thread go on: whether it did.
pub(crate) fn recover(record: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    if record.ExceptionCode != EXCEPTION_ACCESS_VIOLATION || ctx.R15 != 0 {
        return false;
    }
    let Some(base) = (ctx.Rip as usize).checked_sub(READ.0) else { return false };
    base == TITLE.load(Relaxed) && recover_at(base, record, ctx)
}

fn recover_at(base: usize, record: &EXCEPTION_RECORD, ctx: &mut CONTEXT) -> bool {
    if record.NumberParameters != 2
        || record.ExceptionInformation[..2] != [0, 0]
        || ctx.R15 != 0
        || !(1..=MOST_ARGS).contains(&ctx.R14)
        || base == 0
        || base.checked_add(READ.0) != Some(ctx.Rip as usize)
        || read(base + READ.0) != Some(READ.1)
        || read(base + GO_ON.0) != Some(GO_ON.1)
    {
        return false;
    }
    let Some(call) = call_of(ctx) else { return false };
    let (kind, method, at, script) = (ctx.Rbx as u32, ctx.Rbp as u32, call.at, call.script);
    if !call.tested {
        let n = record_site(C_UNTESTED, script, at);
        if n <= 8 || n.is_power_of_two() {
            crate::crash::report_script_null_untested(script, method, kind, at, n);
        }
        return false;
    }
    let top = call.args + 8;
    let mut wrote = 0;
    // SAFETY: the kernel checks the place, which was read above as the script stack's top; the
    // new top is inside the arguments it held.
    let ok = unsafe { WriteProcessMemory(GetCurrentProcess(), ctx.R13 as *mut _, (&raw const top).cast(), 8, &mut wrote) };
    if ok == 0 || wrote != 8 {
        return false;
    }
    ctx.Rbp = call.vm as u64;
    ctx.Rdi = ctx.R14 * 8;
    ctx.Rip = (base + GO_ON.0) as u64;
    let n = record_site(C_CALL, script, at);
    if n <= 8 || n.is_power_of_two() {
        crate::crash::report_script_null_call(script, method, kind, at, n);
    }
    true
}

/// A call as the interpreter holds it: the script's state, the first argument's address, the
/// script's number and the place in it, and whether its answer is tested next.
struct Call {
    vm: usize,
    args: usize,
    script: u32,
    at: usize,
    tested: bool,
}

fn call_of(ctx: &CONTEXT) -> Option<Call> {
    let program = word(ctx.Rsp as usize, 0x50)?;
    let vm = word(ctx.Rsp as usize, 0x58)?;
    let pc = ctx.Rsi as usize;
    if vm.checked_add(0x90)? != ctx.R13 as usize || word(word(vm, 0x48)?, 0)? != pc {
        return None;
    }
    let args = word(vm, 0x90)?.checked_sub(ctx.R14 as usize * 8)?;
    if !args.is_multiple_of(8) || word(args, 0)? != 0 {
        return None;
    }
    Some(Call {
        vm,
        args,
        script: u32::from_le_bytes(read(program.checked_add(0x10)?)?),
        at: pc.checked_sub(word(program, 0xe8)?)?,
        tested: tests_the_answer(read(pc)?),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_steps_that_test_the_answer_count() {
        // The two scripts whose steps are known: a jump on the answer, and 2 pushed and compared.
        assert!(tests_the_answer([0x20, 0xa6, 0xc7, 0x7a]));
        assert!(tests_the_answer([0x57, 0x14, 0x45, 0x4c]));
        // The number pushed, then something else; and neither.
        assert!(!tests_the_answer([0x57, 0x14, 0x57, 0x14]));
        assert!(!tests_the_answer([0, 0, 0x45, 0x4c]));
        assert!(!tests_the_answer([0x45, 0x4c, 0x57, 0x14]));
        assert_eq!((step([0x57, 0x14]), step([0x45, 0x4c]), step([0x20, 0xa6])), (0x23, 0xa9, 0xa0));
    }

    #[test]
    fn on_unless_0() {
        assert!(!off(None));
        assert!(!off(Some("1".as_ref())));
        assert!(off(Some("0".as_ref())));
    }

    #[test]
    fn a_tested_call_without_an_object_is_answered_and_others_are_left() {
        let gap = GO_ON.0 - READ.0;
        let mut image = vec![0u8; gap + GO_ON.1.len()];
        image[..READ.1.len()].copy_from_slice(&READ.1);
        image[gap..].copy_from_slice(&GO_ON.1);
        let base = image.as_ptr() as usize - READ.0;
        let mut code = [0u8, 0, 0, 0, 0x57, 0x14, 0x45, 0x4c];
        let first = code.as_mut_ptr();
        let pc = first as usize + 4;
        // SAFETY: a byte of `code`, which outlives every call.
        let step = |b: u8| unsafe { std::ptr::write_volatile(first.add(4), b) };
        let mut program = [0usize; 30];
        program[2] = 0x1234_5678;
        program[0xe8 / 8] = first as usize;
        let frame = [pc];
        let stack = [123usize, 0, 7, 8, 9, 10];
        let full = stack.as_ptr().wrapping_add(6) as usize;
        let mut vm = [0usize; 19];
        vm[0x48 / 8] = frame.as_ptr() as usize;
        vm[0x90 / 8] = full;
        let mut rsp = [0usize; 12];
        rsp[0x50 / 8] = program.as_ptr() as usize;
        rsp[0x58 / 8] = vm.as_ptr() as usize;
        // SAFETY: plain numbers, pointers and byte arrays.
        let (mut ctx, mut record): (CONTEXT, EXCEPTION_RECORD) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        ctx.Rip = (base + READ.0) as u64;
        ctx.Rsp = rsp.as_ptr() as u64;
        ctx.R13 = vm.as_mut_ptr().wrapping_add(0x90 / 8) as u64;
        ctx.R14 = 5;
        ctx.Rsi = pc as u64;
        record.ExceptionCode = EXCEPTION_ACCESS_VIOLATION;
        record.NumberParameters = 2;

        // Its answer not tested, a write, no arguments, an object there: left.
        step(0);
        assert!(!recover_at(base, &record, &mut ctx));
        step(0x57);
        record.ExceptionInformation[0] = 1;
        assert!(!recover_at(base, &record, &mut ctx));
        record.ExceptionInformation[0] = 0;
        ctx.R14 = 0;
        assert!(!recover_at(base, &record, &mut ctx));
        ctx.R14 = 4;
        assert!(!recover_at(base, &record, &mut ctx));
        ctx.R14 = 5;
        image[gap] ^= 1;
        assert!(!recover_at(base, &record, &mut ctx));
        image[gap] ^= 1;
        // SAFETY: read as the kernel wrote it, if it did.
        let top = || unsafe { std::ptr::read_volatile(vm.as_ptr().add(0x90 / 8)) };
        assert_eq!(top(), full);

        assert!(recover_at(base, &record, &mut ctx));
        assert_eq!(top(), full - 4 * 8);
        assert_eq!((ctx.Rip as usize, ctx.Rbp as usize, ctx.Rsi as usize), (base + GO_ON.0, vm.as_ptr() as usize, pc));
        assert_eq!(stack, [123, 0, 7, 8, 9, 10]);
    }

    #[test]
    fn notice_reports_first_eight_then_doublings() {
        let said: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
        assert!(take_notice(&said, &Counts([0; 2])).is_none());
        for n in 1..=8 {
            let msg = take_notice(&said, &Counts([n, 0])).expect("first eight should emit");
            assert!(msg.contains(&format!("calls={n}")), "{msg}");
        }
        assert!(take_notice(&said, &Counts([9, 0])).is_none());
        assert!(take_notice(&said, &Counts([15, 0])).is_none());
        let msg = take_notice(&said, &Counts([16, 0])).expect("doubling should emit");
        assert!(msg.contains("calls=16"), "{msg}");
    }
}
