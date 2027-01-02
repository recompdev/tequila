//! The text lookup, shared between a title watcher and the mods that hooked it first.
//!
//! A title watcher hooks the lookup as the title begins, and only if it finds the title's own first [`STOCK`] bytes. A mod that started before has its
//! jump there by then. So its jump is taken out just before the title runs ([`stand_aside`]), and put back into the chain when the title makes its
//! window ([`rejoin`]): the watcher's copy of the title's first [`SPLIT`] bytes goes on at the lookup's eighth byte, where a jump now leads to a few
//! instructions of ours that undo those [`SPLIT`] bytes and enter the earlier mod's hook as if the lookup had just been called.
//!
//! ```text
//! lookup:     watcher's hook -> watcher's copy (7 bytes) -> lookup+7: jmp ours
//! ours:       add rsp, 40h; pop rbx; pop rdi; pop rsi; jmp <the earlier hook>
//! earlier:    its hook -> its copy (12 bytes) -> lookup+12
//! ```
//!
//! That needs the earlier hook to go on behind all [`STOCK`] bytes, which it shows by having traps over everything behind its jump.
//!
//! A hook of MinHook's writes five bytes only, and its copy of the first [`SPLIT`] bytes goes on at the lookup's eighth byte. With ours there it
//! would lead round for ever. So the address that copy goes on at is aimed at a second block of ours first, which does what the lookup does from its
//! eighth byte to its thirteenth and goes on there. That is only done where the hook's jump leads into MinHook's own layout, byte for byte:
//!
//! ```text
//! copy:       <7 bytes>; jmp [rip+0] <lookup+7>      becomes <ours+32>
//! relay:      jmp [rip+0] <the hook>                 (the jump at the lookup leads here)
//! ```
//!
//! Any other shape is left as it is.
use std::sync::Mutex;

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{
    MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// The text lookup of 1.0.2.1.
const TEXT: usize = 0x0375_D280;
/// Its first bytes: `push rsi; push rdi; push rbx; sub rsp, 40h; xor r9d, r9d; xor esi, esi`.
const STOCK: [u8; 12] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x40, 0x45, 0x31, 0xC9, 0x31, 0xF6,
];
/// The pushes and the stack's room, which a watcher's copy runs.
const SPLIT: usize = 7;
/// `add rsp, 40h; pop rbx; pop rdi; pop rsi; jmp [rip+0]`, followed by the address.
const UNDO: [u8; 13] = [
    0x48, 0x83, 0xC4, 0x40, 0x5B, 0x5F, 0x5E, 0xFF, 0x25, 0, 0, 0, 0,
];

/// `jmp [rip+0]`, followed by the address.
const FAR: [u8; 6] = [0xFF, 0x25, 0, 0, 0, 0];
/// Where in our block the lookup goes on for an earlier hook's copy.
const ON: usize = 32;

/// A hook taken out of the lookup for the time being.
#[derive(Clone, Copy)]
struct Aside {
    at: usize,
    jump: [u8; 12],
    /// Where the hook's copy keeps the address of the lookup's eighth byte, if it goes on there.
    back: Option<usize>,
}

static ASIDE: Mutex<Option<Aside>> = Mutex::new(None);

/// Takes an earlier mod's jump out of the lookup, so that a title watcher finds the title's own bytes.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs.
pub(crate) unsafe fn stand_aside(base: usize) {
    // SAFETY: the lookup of this build, by the caller.
    let aside = unsafe { take_out(base + TEXT) };
    *ASIDE.lock().unwrap_or_else(|e| e.into_inner()) = aside;
}

/// Puts what [`stand_aside`] took out back into the chain, behind whatever hooks the lookup by now. Without a hold nothing happens.
pub(crate) fn rejoin() {
    let aside = ASIDE.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(aside) = aside {
        // SAFETY: promised to `stand_aside`; the title has no window yet, and so asks for no text of its menus.
        unsafe { put_back(aside) };
    }
}

/// Where the five bytes `E9 rel32` at `at` lead.
fn destination(at: usize, jump: &[u8]) -> usize {
    (at + 5).wrapping_add_signed(i32::from_le_bytes([jump[1], jump[2], jump[3], jump[4]]) as isize)
}

fn runs(at: usize) -> bool {
    // SAFETY: plain data, filled by VirtualQuery.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query of our own address space.
    let got = unsafe {
        VirtualQuery(
            at as *const _,
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    got != 0
        && info.State == 0x1000
        && info.Protect & 0x101 == 0
        && matches!(info.Protect & 0xFF, 0x20 | 0x40 | 0x80)
}

/// Where MinHook's copy keeps the address it goes on at, if `relay` is the relay of a hook of its on the lookup at `at`: the copy of the first
/// [`SPLIT`] bytes, the jump to the eighth, then the relay.
fn copy_back(at: usize, relay: usize) -> Option<usize> {
    const JUMP: usize = FAR.len() + 8;
    let copy = relay.checked_sub(SPLIT + JUMP)?;
    if !runs(copy) || !runs(relay + JUMP - 1) {
        return None;
    }
    // SAFETY: readable code from end to end (both ends asked above; it is shorter than a page).
    let slot = unsafe { std::slice::from_raw_parts(copy as *const u8, SPLIT + 2 * JUMP) };
    let back = SPLIT + FAR.len();
    (slot[..SPLIT] == STOCK[..SPLIT]
        && slot[SPLIT..back] == FAR
        && slot[back..SPLIT + JUMP] == ((at + SPLIT) as u64).to_le_bytes()
        && slot[SPLIT + JUMP..SPLIT + JUMP + FAR.len()] == FAR)
        .then_some(copy + back)
}

/// # Safety
/// `at` is the start of the lookup, or of a stand-in of twelve readable bytes, and nothing runs it.
unsafe fn take_out(at: usize) -> Option<Aside> {
    // SAFETY: by contract.
    let jump: [u8; 12] = unsafe { std::ptr::read_unaligned(at as *const [u8; 12]) };
    if jump == STOCK {
        return None;
    }
    let mut back = None;
    let shared = jump[0] == 0xE9 && runs(destination(at, &jump)) && {
        jump[5..].iter().all(|&b| b == 0xCC) || {
            // (The sixth and seventh bytes are never run: the hook goes on at the eighth.)
            if jump[SPLIT..] == STOCK[SPLIT..] {
                back = copy_back(at, destination(at, &jump));
            }
            back.is_some()
        }
    };
    if !shared {
        tracing::warn!(found = ?jump, "mods: the text lookup was changed in a way that cannot be shared; a title watcher may refuse to hook it");
        return None;
    }
    // SAFETY: by contract; compared again as it is written.
    if let Err(e) = unsafe { larp_loader::patch(at, &jump, &STOCK) } {
        tracing::warn!("mods: the text lookup cannot be shared: {e}");
        return None;
    }
    tracing::info!(
        "mods: an earlier hook of the text lookup stands aside until the title watcher has hooked it"
    );
    Some(Aside { at, jump, back })
}

/// # Safety
/// As [`take_out`], which gave `aside`.
unsafe fn put_back(Aside { at, jump, back }: Aside) {
    // SAFETY: by the contract of `take_out`.
    let now: [u8; 12] = unsafe { std::ptr::read_unaligned(at as *const [u8; 12]) };
    if now != STOCK
        && now[0] == 0xE9
        && now[SPLIT..] == STOCK[SPLIT..]
        && runs(destination(at, &now))
    {
        // SAFETY: the watcher's copy runs the first bytes and goes on here; `jump` led to a hook that goes on behind all of them, or whose copy
        // goes on where `back` says, which `join` aims past here.
        match unsafe { join(at, destination(at, &jump), back) } {
            Ok(()) => {
                return tracing::info!(
                    "mods: the text lookup is shared: the title watcher's hook first, then the earlier one"
                );
            }
            Err(e) => tracing::warn!("mods: the text lookup cannot be shared: {e}"),
        }
    } else if now != STOCK {
        tracing::warn!(found = ?now, "mods: the text lookup was hooked in a way that cannot be shared; the earlier hook is put back in its place");
    }
    // Nobody hooked it, or what did cannot be joined: as the earlier mod had it.
    // SAFETY: whole instructions of the title's or a hook's jump, compared as they are written.
    if let Err(e) = unsafe { larp_loader::patch(at, &now, &jump) } {
        tracing::warn!("mods: the earlier hook of the text lookup could not be put back: {e}");
    }
}

/// Aims the lookup's eighth byte at code of ours that enters `earlier` as the lookup itself was entered.
///
/// # Safety
/// `at` holds the title's bytes from [`SPLIT`] on, reached only with its first [`SPLIT`] bytes run, and `earlier` takes the lookup's call. `back`
/// is what [`copy_back`] gave for `earlier`, if its copy goes on at the eighth byte.
unsafe fn join(at: usize, earlier: usize, back: Option<usize>) -> Result<(), String> {
    let mut code = UNDO.to_vec();
    code.extend_from_slice(&(earlier as u64).to_le_bytes());
    if back.is_some() {
        // The lookup's own instructions from its eighth byte, then on at its thirteenth.
        code.resize(ON, 0xCC);
        code.extend_from_slice(&STOCK[SPLIT..]);
        code.extend_from_slice(&FAR);
        code.extend_from_slice(&((at + STOCK.len()) as u64).to_le_bytes());
    }
    let ours = larp_loader::near_data(at, code.len()).map_err(|e| e.to_string())?;
    // SAFETY: a block of ours of at least that length, written before anything leads there.
    unsafe {
        std::ptr::copy_nonoverlapping(code.as_ptr(), ours as *mut u8, code.len());
        let mut old = 0;
        if VirtualProtect(ours as *const _, code.len(), PAGE_EXECUTE_READ, &mut old) == 0 {
            return Err("our code cannot be made executable".into());
        }
        FlushInstructionCache(GetCurrentProcess(), ours as *const _, code.len());
    }
    let site = at + SPLIT;
    let to =
        i32::try_from(ours as i64 - (site + 5) as i64).map_err(|_| "our code is out of reach")?;
    let mut new = [0xE9, 0, 0, 0, 0];
    new[1..].copy_from_slice(&to.to_le_bytes());
    let old_back = (site as u64).to_le_bytes();
    let new_back = ((ours + ON) as u64).to_le_bytes();
    if let Some(back) = back {
        // First, so that nothing can lead round: until the jump below is there, this does what the eighth byte does.
        // SAFETY: the address the earlier hook's copy jumps through, compared as it is written.
        unsafe { larp_loader::patch(back, &old_back, &new_back) }.map_err(|e| e.to_string())?;
    }
    // SAFETY: the two whole instructions there, five bytes; by contract.
    let joined =
        unsafe { larp_loader::patch(site, &STOCK[SPLIT..], &new) }.map_err(|e| e.to_string());
    if let (Err(_), Some(back)) = (&joined, back) {
        // SAFETY: what was written just now.
        if let Err(e) = unsafe { larp_loader::patch(back, &new_back, &old_back) } {
            tracing::warn!(
                "mods: the earlier hook's copy still goes on through our code, which does the same: {e}"
            );
        }
    }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
    };

    type Lookup = unsafe extern "system" fn(usize, u32, u32) -> u64;

    /// The title's first bytes, then `mov eax, edx; add rsp, 40h; pop rbx; pop rdi; pop rsi; ret`.
    fn lookup() -> usize {
        let body = [0x89, 0xD0, 0x48, 0x83, 0xC4, 0x40, 0x5B, 0x5F, 0x5E, 0xC3];
        // SAFETY: a page of its own, written within its length.
        unsafe {
            let page = VirtualAlloc(
                std::ptr::null(),
                0x1000,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            )
            .cast::<u8>();
            assert!(!page.is_null());
            std::ptr::copy_nonoverlapping(STOCK.as_ptr(), page, STOCK.len());
            std::ptr::copy_nonoverlapping(body.as_ptr(), page.add(STOCK.len()), body.len());
            page as usize
        }
    }

    unsafe fn call(at: usize, key: u32) -> u64 {
        // SAFETY: the stand-in has the lookup's signature.
        unsafe { std::mem::transmute::<usize, Lookup>(at)(0, key, 0) }
    }

    /// Each hook adds its digit behind what the one it calls answered, so the answer shows who ran, and in what order.
    macro_rules! hook {
        ($name:ident, $next:ident, $digit:literal) => {
            static $next: AtomicUsize = AtomicUsize::new(0);
            unsafe extern "system" fn $name(context: usize, key: u32, flag: u32) -> u64 {
                // SAFETY: stored by whoever installed this hook.
                let next: Lookup = unsafe { std::mem::transmute($next.load(Ordering::SeqCst)) };
                // SAFETY: the same arguments.
                unsafe { next(context, key, flag) * 10 + $digit }
            }
        };
    }

    /// As some mods do it: the caller's copy is seven bytes and a jump back to the eighth; only those seven are overwritten.
    fn watch(at: usize, hook: Lookup, next: &AtomicUsize) -> Result<(), ()> {
        // SAFETY: the stand-in's first twelve bytes.
        if unsafe { std::ptr::read_unaligned(at as *const [u8; 12]) } != STOCK {
            return Err(());
        }
        let copy = larp_loader::near_data(at, 64).unwrap();
        let relay = copy + 32;
        let rel = |from: usize, to: usize| {
            let mut jump = [0xE9, 0, 0, 0, 0];
            jump[1..].copy_from_slice(&((to as i64 - (from + 5) as i64) as i32).to_le_bytes());
            jump
        };
        let mut far = vec![0x48, 0xB8];
        far.extend_from_slice(&(hook as usize as u64).to_le_bytes());
        far.extend_from_slice(&[0xFF, 0xE0]);
        let mut patch = [0x90; SPLIT];
        patch[..5].copy_from_slice(&rel(at, relay));
        // SAFETY: a block of ours, then the stand-in's first instructions.
        unsafe {
            std::ptr::copy_nonoverlapping(STOCK.as_ptr(), copy as *mut u8, SPLIT);
            std::ptr::copy_nonoverlapping(
                rel(copy + SPLIT, at + SPLIT).as_ptr(),
                (copy + SPLIT) as *mut u8,
                5,
            );
            std::ptr::copy_nonoverlapping(far.as_ptr(), relay as *mut u8, far.len());
            let mut old = 0;
            VirtualProtect(copy as *const _, 64, PAGE_EXECUTE_READ, &mut old);
            next.store(copy, Ordering::SeqCst);
            larp_loader::patch(at, &STOCK[..SPLIT], &patch).unwrap();
        }
        Ok(())
    }

    #[test]
    fn a_watcher_and_an_earlier_hook_both_run() {
        hook!(earlier, EARLIER, 1);
        hook!(watcher, WATCHER, 2);
        hook!(front, FRONT, 3);
        let at = lookup();
        // SAFETY: the stand-in is nobody else's, and each hook has its signature.
        unsafe {
            assert_eq!(call(at, 7), 7);
            larp_loader::detour(at, &STOCK, &[], earlier as Lookup as usize, &EARLIER).unwrap();
            assert_eq!(call(at, 7), 71);
            assert!(
                watch(at, watcher, &WATCHER).is_err(),
                "the watcher refuses another's jump"
            );
            let aside = take_out(at).unwrap();
            assert_eq!(call(at, 7), 7);
            watch(at, watcher, &WATCHER).unwrap();
            put_back(aside);
            assert_eq!(call(at, 7), 712);
            // One more goes in front, as the pause menu's does: it calls what the jump at the start led to.
            let jump: [u8; 5] = std::ptr::read_unaligned(at as *const [u8; 5]);
            FRONT.store(destination(at, &jump), Ordering::SeqCst);
            larp_loader::jmp_site(at, &jump, front as Lookup as usize).unwrap();
            for _ in 0..100 {
                assert_eq!(call(at, 7), 7123);
            }
        }
    }

    #[test]
    fn without_a_watcher_the_earlier_hook_comes_back_as_it_was() {
        hook!(earlier, EARLIER, 1);
        let at = lookup();
        // SAFETY: as above.
        unsafe {
            larp_loader::detour(at, &STOCK, &[], earlier as Lookup as usize, &EARLIER).unwrap();
            let hooked: [u8; 12] = std::ptr::read_unaligned(at as *const [u8; 12]);
            put_back(take_out(at).unwrap());
            assert_eq!(std::ptr::read_unaligned(at as *const [u8; 12]), hooked);
            assert_eq!(call(at, 7), 71);
        }
    }

    #[test]
    fn a_later_hook_that_cannot_be_joined_gives_way_to_the_earlier_one() {
        hook!(earlier, EARLIER, 1);
        hook!(long, LONG, 2);
        let at = lookup();
        // SAFETY: as above.
        unsafe {
            larp_loader::detour(at, &STOCK, &[], earlier as Lookup as usize, &EARLIER).unwrap();
            let hooked: [u8; 12] = std::ptr::read_unaligned(at as *const [u8; 12]);
            let aside = take_out(at).unwrap();
            // (Its copy goes on at the thirteenth byte, past where ours could be reached.)
            larp_loader::detour(at, &STOCK, &[], long as Lookup as usize, &LONG).unwrap();
            put_back(aside);
            assert_eq!(std::ptr::read_unaligned(at as *const [u8; 12]), hooked);
            assert_eq!(call(at, 7), 71);
        }
    }

    /// As MinHook does it: five bytes of jump, to a relay behind a copy of seven bytes that goes on at the eighth.
    /// Gives where the copy keeps that address.
    fn short_hook(at: usize, hook: Lookup, next: &AtomicUsize) -> usize {
        let slot = larp_loader::near_data(at, 64).unwrap();
        let mut code = STOCK[..SPLIT].to_vec();
        code.extend_from_slice(&FAR);
        code.extend_from_slice(&((at + SPLIT) as u64).to_le_bytes());
        let relay = slot + code.len();
        code.extend_from_slice(&FAR);
        code.extend_from_slice(&(hook as usize as u64).to_le_bytes());
        let mut jump = [0xE9, 0, 0, 0, 0];
        jump[1..].copy_from_slice(&((relay as i64 - (at + 5) as i64) as i32).to_le_bytes());
        // SAFETY: a block of ours, then the stand-in's first five bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), slot as *mut u8, code.len());
            let mut old = 0;
            VirtualProtect(slot as *const _, 64, PAGE_EXECUTE_READ, &mut old);
            next.store(slot, Ordering::SeqCst);
            larp_loader::patch(at, &STOCK[..5], &jump).unwrap();
        }
        slot + SPLIT + FAR.len()
    }

    unsafe fn bytes(at: usize) -> [u8; 12] {
        // SAFETY: the stand-in's first twelve bytes.
        unsafe { std::ptr::read_unaligned(at as *const [u8; 12]) }
    }

    #[test]
    fn a_watcher_and_an_earlier_five_byte_hook_both_run_once() {
        hook!(earlier, EARLIER, 1);
        hook!(watcher, WATCHER, 2);
        let at = lookup();
        short_hook(at, earlier, &EARLIER);
        // SAFETY: as above.
        unsafe {
            assert_eq!(call(at, 7), 71);
            let aside = take_out(at).unwrap();
            assert_eq!(bytes(at), STOCK);
            watch(at, watcher, &WATCHER).unwrap();
            put_back(aside);
            for _ in 0..100 {
                assert_eq!(call(at, 7), 712);
            }
        }
    }

    #[test]
    fn a_five_byte_hook_comes_back_as_it_was() {
        hook!(earlier, EARLIER, 1);
        hook!(long, LONG, 2);
        let at = lookup();
        let back = short_hook(at, earlier, &EARLIER);
        // SAFETY: as above.
        unsafe {
            let hooked = bytes(at);
            put_back(take_out(at).unwrap());
            assert_eq!(bytes(at), hooked);
            assert_eq!(call(at, 7), 71);
            // Behind a hook that cannot be joined, too, and its copy still goes on at the eighth byte.
            let aside = take_out(at).unwrap();
            larp_loader::detour(at, &STOCK, &[], long as Lookup as usize, &LONG).unwrap();
            put_back(aside);
            assert_eq!(bytes(at), hooked);
            assert_eq!(
                std::ptr::read_unaligned(back as *const u64),
                (at + SPLIT) as u64
            );
            assert_eq!(call(at, 7), 71);
        }
    }

    #[test]
    fn unknown_bytes_are_left_as_they_are() {
        hook!(earlier, EARLIER, 1);
        // SAFETY: stand-ins and blocks of the test's own.
        unsafe {
            // MinHook's jump, but its copy goes on somewhere else.
            let at = lookup();
            let back = short_hook(at, earlier, &EARLIER);
            larp_loader::patch(
                back,
                &((at + SPLIT) as u64).to_le_bytes(),
                &((at + STOCK.len()) as u64).to_le_bytes(),
            )
            .unwrap();
            let hooked = bytes(at);
            assert!(take_out(at).is_none());
            assert_eq!(bytes(at), hooked);
            // Not a jump of this kind at all.
            let at = lookup();
            larp_loader::patch(at, &STOCK[..2], &[0xEB, 0x10]).unwrap();
            let changed = bytes(at);
            assert!(take_out(at).is_none());
            assert_eq!(bytes(at), changed);
        }
    }

    #[test]
    fn only_a_jump_with_traps_behind_it_stands_aside() {
        hook!(short, SHORT, 1);
        let at = lookup();
        // SAFETY: as above.
        unsafe {
            assert!(take_out(at).is_none(), "nothing to take out");
            // A jump that leaves the rest in place may go back to the eighth byte, which would then lead round for ever.
            watch(at, short, &SHORT).unwrap();
            let hooked: [u8; 12] = std::ptr::read_unaligned(at as *const [u8; 12]);
            assert!(take_out(at).is_none());
            assert_eq!(std::ptr::read_unaligned(at as *const [u8; 12]), hooked);
            assert_eq!(call(at, 7), 71);
        }
    }
}
