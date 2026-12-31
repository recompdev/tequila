//! A thing drawn beside its entity's place does not count as moving for the light from walls and floors.
//!
//! Every thing in the ray-traced scene says how far it went since the last frame. Rays that hit something moving make the light's probes near them
//! forget what they gathered, so that light follows a car or a person (`shaders/native/6bb493a39685ddcc.compute.hlsl`).
//!
//! The engine takes the entity's place now less the thing's place in the last frame, which each kind of thing gives itself. One kind has a matrix of
//! its own, the entity's times an offset ([`OWN_LAST`] gives the last frame's, at +0x1e0; this frame's is at +0x160): caps and bags on a shop's
//! shelves, for one. For it the number was the offset, up to a metre, in every frame and without anything moving. All probes around such a shelf
//! forgot their light in every frame, and the light on it flickered with the 32 frames the probes' rays go round in, however long anything after
//! them remembers.
//!
//! Here such a thing's own place now is what its own last place is taken from. Both of its updates write it before the engine's comes to this.
use super::title_code::{self, Site};

/// `vmovdqa xmm0, [rbx + 0x70]`: rbx the entity, rdi the thing. Behind it rax, rcx and the flags are written before they are read.
const PLACE: Site = Site { at: 0x0008_FAA3, bytes: &[0xc5, 0xf9, 0x6f, 0x43, 0x70] };
/// What is behind it: `vmovsd xmm7, [..]; mov rax, [rdi]; lea rsi, [rsp + 0x50]; mov rcx, rdi`.
const AFTER: Site = Site {
    at: 0x0008_FAA8,
    bytes: &[0xc5, 0xfb, 0x10, 0x3d, 0xe0, 0xa1, 0x0c, 0x06, 0x48, 0x8b, 0x07, 0x48, 0x8d, 0x74, 0x24, 0x50, 0x48, 0x89, 0xf9],
};
/// `call [rax + 0xb8]`: the thing's matrix in the last frame.
const ASKED: Site = Site { at: 0x0008_FAD5, bytes: &[0xff, 0x90, 0xb8, 0x00, 0x00, 0x00] };
/// What answers it for things with a matrix of their own: `vmovaps xmm0, [rcx + 0x1f0]; vmovaps xmm1, [rcx + 0x200]`.
const OWN_LAST: Site =
    Site { at: 0x055B_F750, bytes: &[0xc5, 0xf8, 0x28, 0x81, 0xf0, 0x01, 0x00, 0x00, 0xc5, 0xf8, 0x28, 0x89, 0x00, 0x02, 0x00, 0x00] };

#[rustfmt::skip]
fn stub(own_last: usize) -> Vec<u8> {
    let mut code = vec![
        0xc5, 0xf9, 0x6f, 0x43, 0x70,                         // vmovdqa xmm0, [rbx + 0x70]
        0x48, 0x8b, 0x07,                                     // mov  rax, [rdi]
        0x48, 0xb9,                                           // mov  rcx, own_last
    ];
    code.extend((own_last as u64).to_le_bytes());
    code.extend([
        0x48, 0x39, 0x88, 0xb8, 0x00, 0x00, 0x00,             // cmp  [rax + 0xb8], rcx
        0x75, 0x08,                                           // jne  +8
        0xc5, 0xf9, 0x6f, 0x87, 0x90, 0x01, 0x00, 0x00,       // vmovdqa xmm0, [rdi + 0x190]
        0xc3,                                                 // ret
    ]);
    code
}

/// # Safety
/// `base` is the mapped image, and nothing of it runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract; the stub touches only what the code behind the place writes first.
    unsafe {
        title_code::compare(base, &[&PLACE, &AFTER, &ASKED, &OWN_LAST])?;
        larp_loader::call_stub(base + PLACE.at, PLACE.bytes, &stub(base + OWN_LAST.at)).map_err(|e| e.to_string())
    }
}

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(base: usize) {
    // SAFETY: by contract.
    match unsafe { place(base) } {
        Ok(()) => tracing::info!("ray tracing: things drawn beside their entity's place no longer count as moving"),
        Err(why) => tracing::warn!("ray tracing: things drawn beside their entity's place still count as moving: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

    #[repr(align(16))]
    struct Bytes([u8; 0x200]);

    /// The place the engine goes on with for a thing whose last matrix is given by `answers`.
    fn taken(answers: usize) -> u8 {
        const OWN: usize = 0x1_4000_1230;
        #[rustfmt::skip]
        let mut code = vec![
            0x57, 0x53,                   // push rdi; push rbx
            0x48, 0x89, 0xcf,             // mov rdi, rcx
            0x48, 0x89, 0xd3,             // mov rbx, rdx
            0xe8, 0x07, 0x00, 0x00, 0x00, // call the stub
            0x66, 0x0f, 0x7e, 0xc0,       // movd eax, xmm0
            0x5b, 0x5f, 0xc3,             // pop rbx; pop rdi; ret
        ];
        code.extend(stub(OWN));
        let mut table = [0usize; 0x20];
        table[0xb8 / 8] = if answers == 0 { OWN } else { answers };
        let (mut thing, mut entity) = (Bytes([0; 0x200]), Bytes([0; 0x200]));
        thing.0[..8].copy_from_slice(&(table.as_ptr() as usize).to_le_bytes());
        thing.0[0x190] = 1;
        entity.0[0x70] = 2;
        // SAFETY: memory of the test's own, kept for good, larger than the code.
        unsafe {
            let at = VirtualAlloc(std::ptr::null(), 4096, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) as *mut u8;
            assert!(!at.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), at, code.len());
            let run: extern "system" fn(*const u8, *const u8) -> u32 = std::mem::transmute(at);
            run(thing.0.as_ptr(), entity.0.as_ptr()) as u8
        }
    }

    #[test]
    fn a_things_own_last_place_is_taken_from_its_own_place() {
        assert_eq!(taken(0), 1, "a thing with a matrix of its own");
        assert_eq!(taken(0x1_4000_5550), 2, "any other goes by its entity");
    }

    #[test]
    fn goes_only_into_the_code_it_was_written_for() {
        let sites = [&PLACE, &AFTER, &ASKED, &OWN_LAST];
        let image = title_code::image::Image::new(&sites);
        image.refuses_other_code(&sites, place);
        // SAFETY: the test's own image, of which nothing runs.
        unsafe { place(image.base) }.unwrap();
        assert_eq!(image.read(PLACE.at, 1)[0], 0xe8);
        assert_eq!(image.read(AFTER.at, AFTER.bytes.len()), AFTER.bytes);
    }
}
