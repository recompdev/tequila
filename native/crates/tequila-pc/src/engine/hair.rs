//! Hair in the sun's tiles and in the local lights' ray tracing scene.
//!
//! The title sends a tile of the sun's shadows to its four hair programs
//! (`CS_ShadowRenderTiledMiscHair*`) only where a box of type 4 lies, and the one box of that
//! type is made around a character's hair (+0x3b14b9) when bit 28 of the hair's draw flags is
//! set. The bit is put together at +0x3b10a5 from three bytes that +0x5b28110 sets once, at
//! the start, and only where `rt_local_shadows` is above Low. At Low (the title's own)
//! no box is made, the hair's tiles go through `CS_ShadowRenderTiledMiscAlpha`, and hair lit
//! by the sun from behind or from the side glows through its whole volume.
//!
//! Here bit 28 is set independently of the three bytes. The bytes themselves are untouched.
//! The list of boxes is bounded (+0x516e2d0 drops a box when it is full), so more boxes cannot
//! run past its end. The title's bytes are compared first; another build is left alone.
//! `LARP_HAIR_TILE_SHADOWS=0` leaves the sun's tiles as the title made them.
//!
//! `LARP_PC_LAMP_HAIR=1` separately enables the title's strand geometry in the local
//! lights' acceleration structure. The lights' masks, ray tests and filtering are unchanged.
//!
//! From Tequila (`apps/larp/src/hair.rs`), after larp-more-better v0.8.1 (GPL-3.0-or-later).

/// `cmp byte [rip+...], 0 ; je ; mov cl, [..c29] ; or cl, [..c28] ; mov eax, [rbp-10h] ;
/// movzx ecx, cl ; and ecx, 1 ; shl ecx, 1Ch ; jmp +5`: bit 28 of the hair's draw flags from
/// the three boot bytes. The flags-off path (`mov eax, [rbp-10h] ; xor ecx, ecx`) follows at
/// +0x3b10c8, and both meet at +0x3b10cd (`and eax, 0xefffffff ; ... ; or eax, ecx`).
const BIT28_AT: usize = 0x3b_10a5;
const BIT28: [u8; 35] = [
    0x80, 0x3d, 0x34, 0x9a, 0x9c, 0x08, 0x00, 0x74, 0x1a, 0x8a, 0x0d, 0x75, 0x8b, 0x9a, 0x08, 0x0a,
    0x0d, 0x6e, 0x8b, 0x9a, 0x08, 0x8b, 0x45, 0xf0, 0x0f, 0xb6, 0xc9, 0x83, 0xe1, 0x01, 0xc1, 0xe1,
    0x1c, 0xeb, 0x05,
];
/// `mov eax, [rbp-10h] ; mov ecx, 10000000h ; jmp +3b10cd ; nop5`: over the first fifteen
/// bytes, the `cmp`, `je` and `mov cl` they replace, so whole instructions give way to whole
/// instructions. The rest of the block is left in place, never reached.
const SET_BIT28: [u8; 15] = [
    0x8b, 0x45, 0xf0, 0xb9, 0x00, 0x00, 0x00, 0x10, 0xeb, 0x1e, 0x0f, 0x1f, 0x44, 0x00, 0x00,
];

/// The image's bytes at `at`, if they are `bytes`.
fn matches(base: usize, size: usize, at: usize, bytes: &[u8]) -> bool {
    if at.checked_add(bytes.len()).is_none_or(|end| end > size) {
        return false;
    }
    // SAFETY: inside the mapped image (checked against its size).
    unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) == bytes }
}

/// Apply the two independent options before the title runs.
pub(super) fn install(base: usize, size: usize) {
    if larp_core::switch::on("LARP_PC_LAMP_HAIR") {
        lamp_hair(base, size);
    }
    let mode = std::env::var("LARP_HAIR_TILE_SHADOWS").unwrap_or_default();
    let mode = mode.trim().to_ascii_lowercase();
    if matches!(mode.as_str(), "off" | "0") {
        tracing::info!(
            "title patch: hair tile shadows left as the title has them (LARP_HAIR_TILE_SHADOWS=off)"
        );
        return;
    }
    if !matches!(mode.as_str(), "" | "on" | "1") {
        tracing::warn!("title patch: LARP_HAIR_TILE_SHADOWS={mode} is not known (on, off); on");
    }
    // (Not in the line itself: what a line says is not worked out where no log is kept.)
    let what = hair_tile_shadows(base, size);
    tracing::info!("title patch: {what}");
}

// The lamp scene (+0x84cea58) uses the nonzero tier of +0x5b28af0. Its
// settings[0x62] gates strand geometry at +0x3267d57 and +0x3268440 via
// +0x4e966d0. The latter path calls +0x503b340, which fills the 24-byte
// records used by 48426bae580a080c.compute.hlsl and adds the instance with
// mask 1 at +0x503c61d. +0x4e9403e checks the same setting for mask 1 when
// forwarding instances to a child scene. The lamp scene clears it when the
// three local shadow flags are set. Keep the main scene's choice here too.
fn lamp_hair(base: usize, size: usize) {
    const LOAD_ONE: usize = 0x05b2_8c1c;
    const FLAGS: usize = 0x05b2_8c42;
    const STORE: usize = 0x05b2_8c58;
    const EXPECTED: &[u8] = &[
        0x8a, 0x0d, 0xe1, 0x0f, 0x23, 0x03, 0x0a, 0x0d, 0xda, 0x0f, 0x23, 0x03, 0x22, 0x0d, 0x8c,
        0x1e, 0x25, 0x03, 0xf6, 0xd1, 0x20, 0xc1, 0x88, 0x4f, 0x62,
    ];
    if !matches(base, size, LOAD_ONE, &[0xb0, 0x01]) || !matches(base, size, FLAGS, EXPECTED) {
        tracing::warn!("lamp hair: unexpected local scene setup, left unchanged");
        return;
    }
    // SAFETY: before the title runs, replace one whole instruction. AL still
    // holds 1 at the preceding 'and cl, al'. The patch checks the store.
    // Change only 'mov [rdi+62h], cl' to 'mov [rdi+62h], al'.
    let original = &EXPECTED[STORE - FLAGS..];
    match unsafe { larp_loader::patch(base + STORE, original, &[0x88, 0x47, 0x62]) } {
        Ok(()) => tracing::info!(
            "lamp hair: enabled extra geometry in the local RT scene (settings +0x62)"
        ),
        Err(e) => tracing::warn!("lamp hair: local RT scene unchanged: {e}"),
    }
}

fn hair_tile_shadows(base: usize, size: usize) -> String {
    if !matches(base, size, BIT28_AT, &BIT28) {
        return "hair tile shadows left out: the title's bytes are not the ones expected (another build?)".into();
    }
    // SAFETY: the start of a block of this image, compared above, that the title enters only at
    // its first byte (a `jmp` from +0x3b10a1 and the fall-through; nothing else in the image
    // branches into it). The fifteen bytes replaced are three whole instructions, and those
    // written are whole instructions ending in a jump to where the block ends (and a `nop` never
    // reached); no title code runs yet.
    if let Err(e) =
        unsafe { larp_loader::patch(base + BIT28_AT, &BIT28[..SET_BIT28.len()], &SET_BIT28) }
    {
        return format!("hair tile shadows: title+{BIT28_AT:#x} not patched: {e}");
    }
    "hair in the hair tile shadows whatever rt_local_shadows is (LARP_HAIR_TILE_SHADOWS=off leaves it out)".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_jump_lands_where_the_block_ends() {
        // `jmp rel8` at +8 of the patch: the next instruction's address plus its operand.
        let after_jmp = BIT28_AT + 10;
        assert_eq!(SET_BIT28[8], 0xeb);
        assert_eq!(after_jmp + SET_BIT28[9] as usize, 0x3b_10cd);
        // The title's own `jmp +5` at the end of the block lands there too.
        assert_eq!(BIT28[33], 0xeb);
        assert_eq!(BIT28_AT + BIT28.len() + BIT28[34] as usize, 0x3b_10cd);
    }

    #[test]
    fn the_bytes_replaced_are_whole_instructions() {
        // `cmp byte [rip+d32], 0` (7), `je rel8` (2), `mov cl, [rip+d32]` (6).
        assert_eq!(&BIT28[..2], &[0x80, 0x3d]);
        assert_eq!(BIT28[7], 0x74);
        assert_eq!(&BIT28[9..11], &[0x8a, 0x0d]);
        assert_eq!(SET_BIT28.len(), 7 + 2 + 6);
        // `mov ecx, imm32`: bit 28 alone.
        assert_eq!(SET_BIT28[3], 0xb9);
        assert_eq!(
            u32::from_le_bytes(SET_BIT28[4..8].try_into().unwrap()),
            1 << 28
        );
    }

    #[test]
    fn other_bytes_are_left_alone() {
        let image = vec![0xccu8; 0x40_0000];
        let base = image.as_ptr() as usize;
        assert!(hair_tile_shadows(base, image.len()).contains("left out"));
        assert!(hair_tile_shadows(base, 0x3b_10c0).contains("left out"));
    }
}
