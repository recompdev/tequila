//! No memory of the card's behind the work space of the console's own builder of structures for rays (`LARP_PC_RAY_SCRATCH`; `docs/PC_RENDER.md`,
//! "Structures for rays").
//!
//! The engine makes one buffer of 64 MiB (40 on the smaller console) for that builder to write its notes in, and hands its address to the two functions
//! that build. Ours stand in place of both ([`super::rays`]) and take their notes elsewhere, so nobody writes or reads there. The buffer stays what it is
//! to the engine: an object with an address. That address has its place in a window as ever, only with nothing behind it.
//!
//! It is known by where the engine keeps it, and must look as it always does. Anything else gets memory as before. So does whatever else should lie at these
//! addresses: each buffer has memory on its own account, and what the processor writes gets some when it is written ([`Space::write`]).
use std::sync::OnceLock;

use super::State;
use crate::render::buffers::Buffers;
use crate::render::dlss_inputs::says;
use crate::render::space::Space;
use crate::title::get;

/// Where the engine keeps the buffer. (It is there before it has memory: the engine puts such buffers on a list first. Where it makes one at once
/// instead, the place still says something else, and the buffer keeps its memory.)
const KEPT: usize = 0x842_07B0;
/// How large it is, by console (the engine's function at 0x7_5420).
const SIZES: [u64; 2] = [64 << 20, 40 << 20];
/// Words of four bytes that programs only write to, in memory that is the card's alone.
const STRIDE: u16 = 4;
const BIND: u16 = 0x80;
const FLAGS: u16 = 0x1381;

/// `LARP_PC_RAY_SCRATCH=0`: it has memory like any other buffer.
fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_RAY_SCRATCH"))
}

/// Whether the buffer the engine has just made is that one, and was left without memory. Else it is to get some.
///
/// # Safety
/// `object` is a buffer object of the engine's, alive for the call.
pub(super) unsafe fn left_bare(s: &State, object: usize) -> bool {
    // SAFETY: the caller's, and a variable of the engine's.
    on() && unsafe { bare(object, || get(s.base + KEPT), &s.r.space, &s.r.buffers) }
}

/// # Safety
/// As [`left_bare`].
unsafe fn bare(object: usize, kept: impl FnOnce() -> usize, space: &Space, buffers: &Buffers) -> bool {
    // SAFETY: the caller's.
    let Some((address, len)) = (unsafe { looks_right(object) }) else { return false };
    if kept() != object || !Space::holds(address, len) || space.in_arena(address) || space.any_shown(address, len) {
        return false;
    }
    // (What the object was before is over, as when any buffer is made again.)
    buffers.released(object);
    tracing::info!("PC renderer: {} MiB at {address:#x} for the console's builder of structures get no memory of the card's", len >> 20);
    true
}

/// Its bytes, if everything about it is as it always is.
///
/// # Safety
/// As [`left_bare`].
unsafe fn looks_right(object: usize) -> Option<(u64, u64)> {
    // SAFETY: the caller's.
    unsafe {
        let stride = get::<u16>(object + 0xc) & 0xfff;
        let len = u64::from(get::<u32>(object + 8)) * u64::from(stride);
        let right = stride == STRIDE && SIZES.contains(&len) && get::<u16>(object + 0xe) == BIND && get::<u16>(object + 0x10) == FLAGS;
        right.then(|| (get(object + 0x18), len))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use windows::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

    use super::*;
    use crate::render::testgpu::Gpu;

    /// A buffer object of the engine's.
    fn object(address: u64, len: u64, stride: u16, bind: u16, flags: u16) -> Box<[u64; 9]> {
        let mut o = Box::new([0u64; 9]);
        o[1] = len / u64::from(stride) | u64::from(stride) << 32 | u64::from(bind) << 48;
        o[2] = u64::from(flags);
        o[3] = address;
        o
    }

    fn at(o: &[u64; 9]) -> usize {
        o.as_ptr() as usize
    }

    #[test]
    fn only_what_looks_as_it_always_does_is_taken_for_it() {
        const AT: u64 = 0x18_57be_0000;
        // SAFETY: objects of the test's.
        let looks = |o: Box<[u64; 9]>| unsafe { looks_right(at(&o)) };
        assert_eq!(looks(object(AT, 64 << 20, 4, BIND, FLAGS)), Some((AT, 64 << 20)));
        assert_eq!(looks(object(AT, 40 << 20, 4, BIND, FLAGS)), Some((AT, 40 << 20)));
        for other in [
            object(AT, 63 << 20, 4, BIND, FLAGS),
            object(AT, 64 << 20, 16, BIND, FLAGS),
            // Read by programs too, and memory that the processor sees.
            object(AT, 64 << 20, 4, BIND | 8, FLAGS),
            object(AT, 64 << 20, 4, BIND, FLAGS | 2),
        ] {
            assert_eq!(looks(other), None);
        }
    }

    #[test]
    fn it_has_an_address_without_memory_and_all_others_have_both() {
        let Some(gpu) = Gpu::get() else { return };
        const LEN: u64 = 64 << 20;
        // SAFETY: a reservation of the test's own.
        let memory = unsafe { VirtualAlloc(None, LEN as usize, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) };
        assert!(!memory.is_null());
        let address = memory as u64;
        let space = Arc::new(Space::new(&gpu.device).expect("the space"));
        let buffers = Buffers::new(space.clone(), Box::new(|_| {}), Box::new(|_, _| {}));
        let (it, twin) = (object(address, LEN, 4, BIND, FLAGS), object(address, LEN, 4, BIND, FLAGS));
        let backed = || space.counts.backed.load(std::sync::atomic::Ordering::Relaxed);

        // SAFETY: objects of the test's, here and below.
        unsafe {
            assert!(bare(at(&it), || at(&it), &space, &buffers));
            assert_eq!(backed(), 0);
            // Views of it are made as ever: there is a place, but nothing behind it.
            assert!(space.place_of_any(address).is_some() && space.va(address) != 0 && !space.backed(address, 4));

            // One just like it that the engine keeps elsewhere, or that is made before the engine has written down where it is.
            assert!(!bare(at(&twin), || at(&it), &space, &buffers) && !bare(at(&twin), || 0, &space, &buffers));
            // Whoever else lies there has memory on its own account.
            buffers.created(at(&twin));
            assert!(space.backed(address, LEN) && backed() == LEN);

            // An object that had memory and is made again as this one lets it go.
            buffers.released(at(&twin));
            buffers.created(at(&it));
            assert!(bare(at(&it), || at(&it), &space, &buffers));
            assert!(buffers.all().is_empty(), "nobody holds memory any more");
        }
        drop((buffers, space));
        // SAFETY: the test's own reservation, which nobody uses any more.
        unsafe { VirtualFree(memory, 0, MEM_RELEASE).expect("given back") };
    }
}
