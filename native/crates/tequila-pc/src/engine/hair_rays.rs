//! Finer hair in the scene of the rays: its shadows and its mirror images (`LARP_PC_HAIR_RAYS=1`, an experiment, off by default).
//!
//! +0x503b340 chooses, for each character, how many strands become ribbons in the scene of the rays. It adds up the
//! corners of all the hair, compares them with a budget (163,840 indices, half of that without bit 0 of the
//! character's +0xac8), and rounds what may stay down to a power of two, for the character and for each part again.
//! `72f552f4553fb5f9.compute` then makes each ribbon as many times wider as strands were left out (1 / share, at most
//! 100 times), so that the area stays the same. Long hair becomes a few bands, and the sun's rays (mask 0xe5, which
//! has the ribbons' bit 0) lay those bands on the shirt below. The share stands in the upper half of the record's
//! fifth word and is read for that width alone.
//!
//! Three changes, all or none:
//! - a character with bit 0 may keep twice as many strands; the others keep what they had;
//! - the two buffers all characters share are twice as large, so nobody loses a place to that;
//! - the share in the record is its square root: of 1/16 of the strands each is 1 / sqrt(1/16) = 4 times as wide, not
//!   16 times. Where the larger budget lets 1/8 stay in place of 1/16 it is 1 / sqrt(1/8) = 2.8 times. Hair that is kept
//!   whole is as before. The area is no longer the same (1/4 of it at 1/16), so thin places let more light through.
//!
//! What it may take: the title makes the two buffers from the two numbers ([`MADE`]), 12 bytes a corner and 2 an index, so
//! they grow by 8 to 14 MiB. The structures built from the ribbons grow as well, by up to 350,000 triangles in a frame, and
//! they count against the bytes a frame may have for its structures (`render::rays::room`): past that limit something is left
//! out of the frame. Neither that nor the time was measured, and it was not seen in the game yet. So it has to be asked for.
//!
//! What fills the buffers stays inside: the title drops a part of the hair that does not fit its character's budget or the
//! room of all ([`LIMITS`]). It also drops what goes past 1,024 pieces of hair in a frame. That number is not changed here.
//! A piece has up to 65,536 corners, so the room is full long before, unless there are very many small parts.
//!
//! Finer hair (`LARP_PC_RENDER_HAIR`) changes the picture's strands alone, so this goes with it: without it the title's code is
//! left as it is. The title's bytes are compared first; another build is left alone. `rays::room` changes two other numbers in
//! [`QUALITY`] and `bvh_pool` the call of it, neither of them one of these. This has to come before `room`, as it compares the
//! whole function; behind it, it would leave all as it is. (`render::hair_pieces` is about another buffer, the strands' own.)

/// Sets the budgets by the quality of the rays (`ecx`: 0, 3, or any other): the whole function. The character's two
/// budgets (+0x840d920 corners, +0x840d924 indices) get the same number at every quality, which [`BUDGET`] relies on.
const QUALITY_AT: usize = 0x325_e740;
#[rustfmt::skip]
const QUALITY: [u8; 239] = [
    0x48, 0x83, 0xec, 0x28, 0x83, 0xf9, 0x03, 0x74, 0x3e, 0x85, 0xc9, 0x75, 0x7c, 0xb8, 0x00, 0xe0, 0x01, 0x00, 0xc6, 0x05,
    0x7f, 0x20, 0x1c, 0x05, 0x00, 0xc7, 0x05, 0x79, 0x20, 0x1c, 0x05, 0x00, 0x00, 0x10, 0x00, 0x48, 0xc7, 0x05, 0x72, 0x20,
    0x1c, 0x05, 0x00, 0x00, 0xa0, 0x0f, 0xc7, 0x05, 0x70, 0x20, 0x1c, 0x05, 0x00, 0x00, 0x09, 0x00, 0xc7, 0x05, 0x6a, 0x20,
    0x1c, 0x05, 0x00, 0x00, 0x0c, 0x00, 0xe9, 0x88, 0x00, 0x00, 0x00, 0xb8, 0x00, 0x00, 0x10, 0x00, 0xc6, 0x05, 0x45, 0x20,
    0x1c, 0x05, 0x01, 0xc7, 0x05, 0x3f, 0x20, 0x1c, 0x05, 0x00, 0x00, 0x60, 0x00, 0x48, 0xc7, 0x05, 0x38, 0x20, 0x1c, 0x05,
    0x00, 0x00, 0xc0, 0x2b, 0x89, 0x05, 0x3a, 0x20, 0x1c, 0x05, 0x89, 0x05, 0x38, 0x20, 0x1c, 0x05, 0xb8, 0x00, 0x80, 0x02,
    0x00, 0x89, 0x05, 0x61, 0xf1, 0x1a, 0x05, 0x89, 0x05, 0x5f, 0xf1, 0x1a, 0x05, 0xb0, 0x01, 0xeb, 0x54, 0xc6, 0x05, 0x08,
    0x20, 0x1c, 0x05, 0x00, 0xc7, 0x05, 0x02, 0x20, 0x1c, 0x05, 0x00, 0x00, 0x30, 0x00, 0xe8, 0x61, 0x69, 0xe1, 0xfc, 0x84,
    0xc0, 0xb8, 0x00, 0x00, 0xa0, 0x0f, 0xb9, 0x00, 0x00, 0x40, 0x1f, 0xc7, 0x05, 0xf3, 0x1f, 0x1c, 0x05, 0x00, 0x00, 0x0c,
    0x00, 0xc7, 0x05, 0xed, 0x1f, 0x1c, 0x05, 0x00, 0x00, 0x10, 0x00, 0x48, 0x0f, 0x45, 0xc8, 0xb8, 0x00, 0x80, 0x02, 0x00,
    0x48, 0x89, 0x0d, 0xd1, 0x1f, 0x1c, 0x05, 0x89, 0x05, 0x0b, 0xf1, 0x1a, 0x05, 0x89, 0x05, 0x09, 0xf1, 0x1a, 0x05, 0x31,
    0xc0, 0xc6, 0x05, 0xbd, 0xf0, 0x1a, 0x05, 0x01, 0x88, 0x05, 0xb8, 0xf0, 0x1a, 0x05, 0x48, 0x83, 0xc4, 0x28, 0xc3,
];

/// `mov dword [+0x84207e8], 90000h` at quality 0: corners in the shared buffer. Here and below the last four bytes
/// are the number.
const ROOM: [(usize, &[u8], &[u8]); 5] = [
    (
        0x325_e76e,
        &[0xc7, 0x05, 0x70, 0x20, 0x1c, 0x05, 0, 0, 0x09, 0],
        &[0xc7, 0x05, 0x70, 0x20, 0x1c, 0x05, 0, 0, 0x12, 0],
    ),
    // `mov dword [+0x84207ec], 0c0000h`: indices at quality 0.
    (
        0x325_e778,
        &[0xc7, 0x05, 0x6a, 0x20, 0x1c, 0x05, 0, 0, 0x0c, 0],
        &[0xc7, 0x05, 0x6a, 0x20, 0x1c, 0x05, 0, 0, 0x18, 0],
    ),
    // `mov eax, 100000h`: both at quality 3.
    (0x325_e787, &[0xb8, 0, 0, 0x10, 0], &[0xb8, 0, 0, 0x20, 0]),
    // `mov dword [+0x84207e8], 0c0000h` and `mov dword [+0x84207ec], 100000h`: any other quality.
    (
        0x325_e7eb,
        &[0xc7, 0x05, 0xf3, 0x1f, 0x1c, 0x05, 0, 0, 0x0c, 0],
        &[0xc7, 0x05, 0xf3, 0x1f, 0x1c, 0x05, 0, 0, 0x18, 0],
    ),
    (
        0x325_e7f5,
        &[0xc7, 0x05, 0xed, 0x1f, 0x1c, 0x05, 0, 0, 0x10, 0],
        &[0xc7, 0x05, 0xed, 0x1f, 0x1c, 0x05, 0, 0, 0x20, 0],
    ),
];

/// `not al ; and al, 1 ; shrx ecx, [+0x840d924], eax ; shrx eax, [+0x840d920], eax`, with the character's +0xac8 in
/// `al`: the budget, halved without bit 0.
const BUDGET_AT: usize = 0x503_b790;
const BUDGET: [u8; 22] = [
    0xf6, 0xd0, 0x24, 0x01, 0xc4, 0xe2, 0x7b, 0xf7, 0x0d, 0x87, 0x21, 0x3d, 0x03, 0xc4, 0xe2, 0x7b,
    0xf7, 0x05, 0x7a, 0x21, 0x3d, 0x03,
];
/// `mov ecx, [+0x840d924] ; test al, 1 ; je half ; shl ecx, 1 ; jmp both ; half: shr ecx, 1 ; both: mov eax, ecx ;
/// nop4`: doubled with bit 0, halved without it as before. (The flags are set anew right after.)
const BUDGET_NEW: [u8; 22] = [
    0x8b, 0x0d, 0x8e, 0x21, 0x3d, 0x03, 0xa8, 0x01, 0x74, 0x04, 0xd1, 0xe1, 0xeb, 0x02, 0xd1, 0xe9,
    0x89, 0xc8, 0x0f, 0x1f, 0x40, 0x00,
];

/// `vcvtsi2ss xmm0, xmm4, rax ; vmulss xmm0, xmm7, xmm0 ; vdivss xmm0, xmm0, xmm11 ; vaddss xmm0, xmm10, xmm0 ;
/// vcvttss2si rax, xmm0`: the strands kept (`rax`) of all (`xmm11`) in 65,535ths (`xmm7`; 43,690 in one case of the
/// title's), rounded (`xmm10`: 0.5). `shl eax, 10h` follows.
const SHARE_AT: usize = 0x503_bb35;
const SHARE: [u8; 23] = [
    0xc4, 0xe1, 0xda, 0x2a, 0xc0, 0xc5, 0xc2, 0x59, 0xc0, 0xc4, 0xc1, 0x7a, 0x5e, 0xc3, 0xc5, 0xaa,
    0x58, 0xc0, 0xc4, 0xe1, 0xfa, 0x2c, 0xc0,
];
/// `vcvtsi2ss xmm0, xmm4, rax ; vdivss xmm0, xmm0, xmm11 ; vsqrtss xmm0, xmm0, xmm0 ; vmulss xmm0, xmm0, xmm7 ;
/// vcvtss2si eax, xmm0 ; nop`: the same of the root. No more strands are kept than there are, so it is 65,535 at most.
const SHARE_NEW: [u8; 23] = [
    0xc4, 0xe1, 0xda, 0x2a, 0xc0, 0xc4, 0xc1, 0x7a, 0x5e, 0xc3, 0xc5, 0xfa, 0x51, 0xc0, 0xc5, 0xfa,
    0x59, 0xc7, 0xc5, 0xfa, 0x2d, 0xc0, 0x90,
];

/// Who makes the two buffers from the numbers in [`ROOM`]: `mov edx, [+0x84207e8] ; mov r8d, 12` and `mov edi, [+0x84207ec]`.
/// Only compared: if they had another size, more hair would be written than there is room for.
const MADE: [(usize, &[u8]); 2] = [
    (
        0xbf_b320,
        &[
            0x8b, 0x15, 0xc2, 0x54, 0x82, 0x07, 0x41, 0xb8, 0x0c, 0, 0, 0,
        ],
    ),
    (0xbf_b37a, &[0x8b, 0x3d, 0x6c, 0x54, 0x82, 0x07]),
];
/// Who keeps the hair inside them, only compared as well: the character's budget is at most the room (corners, then indices), a frame
/// has 1,024 pieces, and a part must fit what is left of the room (both).
const LIMITS: [(usize, &[u8]); 6] = [
    (0x503_b776, &[0x44, 0x8b, 0x05, 0x6b, 0x50, 0x3e, 0x03]),
    (0x503_b78a, &[0x8b, 0x15, 0x5c, 0x50, 0x3e, 0x03]),
    (0x503_b7a6, &[0x39, 0xd1, 0x0f, 0x42, 0xd1]),
    (0x503_b7b8, &[0x44, 0x39, 0xc0, 0x44, 0x0f, 0x42, 0xc0]),
    (
        0x503_ba8a,
        &[
            0x03, 0x05, 0x84, 0x0d, 0x3d, 0x03, 0x3d, 0, 0x04, 0, 0, 0x0f, 0x87, 0xa8, 0x04, 0, 0,
        ],
    ),
    (
        0x503_bae2,
        &[
            0x03, 0x0d, 0x08, 0x1e, 0x3d, 0x03, 0x3b, 0x0d, 0xfa, 0x4c, 0x3e, 0x03, 0x0f, 0x87,
            0x4f, 0x04, 0, 0, 0x03, 0x05, 0xfa, 0x1d, 0x3d, 0x03, 0x3b, 0x05, 0xec, 0x4c, 0x3e,
            0x03, 0x0f, 0x87, 0x3d, 0x04, 0, 0,
        ],
    ),
];

/// What is changed, in this order: the room before what fills it.
fn changes() -> Vec<(usize, &'static [u8], &'static [u8])> {
    let mut all = ROOM.to_vec();
    all.push((BUDGET_AT, &BUDGET, &BUDGET_NEW));
    all.push((SHARE_AT, &SHARE, &SHARE_NEW));
    all
}

/// On unless a variable says off, as `LARP_PC_RENDER_HAIR` is read where the picture's strands are chosen.
fn unless_off(value: Option<&str>) -> bool {
    !value.map(str::trim).is_some_and(|v| {
        ["0", "off", "false", "no"]
            .iter()
            .any(|off| v.eq_ignore_ascii_case(off))
    })
}

/// Off unless a variable says on.
fn asked(value: Option<&str>) -> bool {
    value.map(str::trim).is_some_and(|v| {
        ["1", "on", "true", "yes"]
            .iter()
            .any(|on| v.eq_ignore_ascii_case(on))
    })
}

/// Whether the rays' hair is made finer, by the two variables.
fn wanted(finer_hair: Option<&str>, own: Option<&str>) -> bool {
    unless_off(finer_hair) && asked(own)
}

/// Whether the image has all the code this knows, by what `read` gives at an offset.
fn known<'a>(read: impl Fn(usize, usize) -> Option<&'a [u8]>) -> bool {
    read(QUALITY_AT, QUALITY.len()) == Some(&QUALITY[..])
        && changes()
            .iter()
            .all(|&(at, old, _)| read(at, old.len()) == Some(old))
        && MADE
            .iter()
            .chain(&LIMITS)
            .all(|&(at, code)| read(at, code.len()) == Some(code))
}

/// Apply it before the title runs.
pub(super) fn install(base: usize, size: usize) {
    let finer = std::env::var("LARP_PC_RENDER_HAIR").ok();
    let own = std::env::var("LARP_PC_HAIR_RAYS").ok();
    if !wanted(finer.as_deref(), own.as_deref()) {
        if asked(own.as_deref()) {
            tracing::info!(
                "hair in the rays: left as the title has it, LARP_PC_HAIR_RAYS needs finer hair (LARP_PC_RENDER_HAIR is off)"
            );
        }
        return;
    }
    let read = |at: usize, len: usize| {
        let inside = at.checked_add(len).is_some_and(|end| end <= size);
        // SAFETY: inside the mapped image (checked against its size).
        inside.then(|| unsafe { std::slice::from_raw_parts((base + at) as *const u8, len) })
    };
    if !known(read) {
        tracing::warn!(
            "hair in the rays: the title's bytes are not the ones expected (another build?), left unchanged"
        );
        return;
    }
    let all = changes();
    for (done, &(at, old, new)) in all.iter().enumerate() {
        // SAFETY: whole instructions, compared above, for whole instructions of the same length; no branch of the title
        // enters them but at their first; no title code runs yet.
        if let Err(e) = unsafe { larp_loader::patch(base + at, old, new) } {
            for &(at, old, new) in all[..done].iter().rev() {
                // SAFETY: as above; this puts back what was there.
                if let Err(e) = unsafe { larp_loader::patch(base + at, new, old) } {
                    tracing::error!("hair in the rays: title+{at:#x} not put back: {e}");
                }
            }
            tracing::warn!("hair in the rays: title+{at:#x} not patched, left unchanged: {e}");
            return;
        }
    }
    tracing::info!(
        "hair in the rays: finer shadows and mirror images of hair (LARP_PC_HAIR_RAYS, an experiment)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The record's share as the title makes it, and as it is made here.
    fn share(kept: u32, all: u32, whole: f32) -> u32 {
        (whole * kept as f32 / all as f32 + 0.5) as u32
    }
    fn share_new(kept: u32, all: u32, whole: f32) -> u32 {
        ((kept as f32 / all as f32).sqrt() * whole).round_ties_even() as u32
    }
    /// How many times wider `72f552f4553fb5f9` makes a ribbon.
    fn wider(share: u32) -> f32 {
        1.0 / (share as f32 / 65535.0).max(0.01)
    }

    #[test]
    fn nothing_is_changed_unless_it_is_asked_for_and_finer_hair_is_on() {
        for nothing in [None, Some(""), Some(" "), Some("2"), Some("maybe")] {
            assert!(!wanted(None, nothing), "{nothing:?}");
            assert!(!wanted(Some("1"), nothing), "{nothing:?}");
        }
        for on in ["1", "on", " ON ", "true", "yes"] {
            assert!(wanted(None, Some(on)));
            assert!(wanted(Some("1"), Some(on)));
        }
        for off in ["0", "off", " OFF ", "false", "no"] {
            assert!(!wanted(Some(off), None));
            assert!(!wanted(Some(off), Some("1")));
            assert!(!wanted(None, Some(off)));
        }
    }

    #[test]
    fn hair_kept_whole_is_as_before() {
        for whole in [65535.0, 43690.0] {
            assert_eq!(share_new(4096, 4096, whole), share(4096, 4096, whole));
        }
    }

    #[test]
    fn a_ribbon_is_never_wider_than_the_titles_and_the_share_fits() {
        for all in [1u32, 7, 1000, 12_345, 60_000] {
            let mut kept = 1;
            while kept <= all {
                for whole in [65535.0, 43690.0] {
                    let (was, is) = (share(kept, all, whole), share_new(kept, all, whole));
                    assert!(is >= was && is <= 65535, "{kept} of {all}: {was} {is}");
                    assert!(wider(is) <= wider(was));
                }
                kept *= 2;
            }
        }
        assert!((wider(share(1, 16, 65535.0)) - 16.0).abs() < 0.01);
        assert!((wider(share_new(1, 16, 65535.0)) - 4.0).abs() < 0.01);
    }

    /// The strands the title keeps of `all`, each of `corners` corners, with room for `budget` corners: a power of two.
    fn kept(all: u32, corners: u32, budget: u32) -> u32 {
        let fits = (budget as f32 / (all * corners) as f32).min(1.0);
        (all as f32 * fits.log2().floor().exp2()) as u32
    }

    #[test]
    fn a_ribbon_is_four_times_as_wide_at_a_sixteenth_and_less_only_where_more_stay() {
        const BUDGET_OF_ONE: u32 = 0x2_8000;
        // 16 times as many corners as the title's budget.
        let (all, corners) = (BUDGET_OF_ONE / 2, 32);
        let width = |budget: u32| wider(share_new(kept(all, corners, budget), all, 65535.0));
        assert_eq!(kept(all, corners, BUDGET_OF_ONE), all / 16);
        assert!(
            (width(BUDGET_OF_ONE) - 4.0).abs() < 0.01,
            "the same share: only the root"
        );
        assert_eq!(kept(all, corners, 2 * BUDGET_OF_ONE), all / 8);
        assert!(
            (width(2 * BUDGET_OF_ONE) - 8f32.sqrt()).abs() < 0.01,
            "bit 0: twice the share"
        );
        // Without bit 0 half the budget as before, so 1/32.
        assert!((width(BUDGET_OF_ONE / 2) - 32f32.sqrt()).abs() < 0.01);
        // Hair that was whole already gains nothing from the budget.
        assert_eq!(
            [1, 2].map(|n| kept(1000, 32, n * BUDGET_OF_ONE)),
            [1000, 1000]
        );
    }

    /// Corners and indices at quality 0, 3 and any other, as they are or as they are changed.
    fn rooms(changed: bool) -> [(u32, u32); 3] {
        let n = ROOM.map(|(_, old, new)| {
            let b = if changed { new } else { old };
            u32::from_le_bytes(b[b.len() - 4..].try_into().unwrap())
        });
        [(n[0], n[1]), (n[2], n[2]), (n[3], n[4])]
    }

    #[test]
    fn the_room_holds_a_whole_budget_and_its_bytes_are_known() {
        // The character's budget at each quality, from the title's own function.
        let budget = |at: usize| u32::from_le_bytes(QUALITY[at..at + 4].try_into().unwrap());
        let budgets = [budget(0x0e), budget(0x75), budget(0xc4)];
        assert_eq!(budgets, [0x1_e000, 0x2_8000, 0x2_8000]);
        let mebibytes =
            |(corners, indices): (u32, u32)| (12 * corners + 2 * indices) as f32 / (1 << 20) as f32;
        let mut more = Vec::new();
        for ((was, is), budget) in rooms(false).into_iter().zip(rooms(true)).zip(budgets) {
            assert!(2 * budget <= is.0.min(is.1));
            // As many characters with a full budget as before.
            assert_eq!(
                (is.0 / (2 * budget), is.1 / (2 * budget)),
                (was.0 / budget, was.1 / budget)
            );
            // A record has 28 bits for where a piece begins and 25 for its length, and a dispatch has at most 65,535 groups of 64.
            assert!(is.0.max(is.1) < 1 << 25 && is.0.max(is.1).div_ceil(64) <= 65_535);
            more.push(mebibytes(is) - mebibytes(was));
        }
        assert_eq!(more, [8.25, 14.0, 11.0]);
    }

    #[test]
    fn full_pieces_alone_never_reach_the_1024_of_a_frame() {
        let pieces = u32::from_le_bytes(LIMITS[4].1[7..11].try_into().unwrap());
        assert_eq!(pieces, 1024);
        // A piece that is not its part's last has more than half of 65,536 corners.
        for (corners, _) in rooms(true) {
            assert!(corners.div_ceil(0x8000) <= 64);
        }
    }

    /// What `bvh_pool` and `rays::room` compare or change in the same function.
    const OTHERS: [(usize, usize); 7] = [
        (0x325_e740, 9),
        (0x325_e759, 10),
        (0x325_e763, 11),
        (0x325_e78c, 7),
        (0x325_e7d0, 10),
        (0x325_e7e1, 5),
        (0x325_e824, 11),
    ];

    #[test]
    fn the_other_changes_of_the_same_function_still_find_their_bytes() {
        for (at, old, _) in changes() {
            for (other, len) in OTHERS {
                assert!(
                    at + old.len() <= other || other + len <= at,
                    "{at:#x} and {other:#x}"
                );
            }
        }
        // And what is only compared is not what is changed.
        for (at, old, _) in changes() {
            for (code, bytes) in MADE.iter().chain(&LIMITS) {
                assert!(
                    at + old.len() <= *code || code + bytes.len() <= at,
                    "{at:#x} and {code:#x}"
                );
            }
        }
    }

    #[test]
    fn what_makes_and_guards_the_buffers_reads_the_changed_numbers() {
        // The address a `[rip+d32]` names whose four bytes begin `from` bytes into the code.
        let to = |(at, code): (usize, &[u8]), from: usize| {
            at + from + 4 + u32::from_le_bytes(code[from..from + 4].try_into().unwrap()) as usize
        };
        let (corners, indices) = (0x842_07e8, 0x842_07ec);
        // (`mov dword [rip+d32], imm32`: the address is counted from behind the number.)
        for (i, number) in [(0, corners), (1, indices), (3, corners), (4, indices)] {
            assert_eq!(to((ROOM[i].0, ROOM[i].1), 2) + 4, number);
        }
        assert_eq!(
            [to(MADE[0], 2), to(LIMITS[0], 3), to(LIMITS[5], 8)],
            [corners; 3]
        );
        assert_eq!(
            [to(MADE[1], 2), to(LIMITS[1], 2), to(LIMITS[5], 26)],
            [indices; 3]
        );
    }

    #[test]
    fn the_shared_room_grows_as_much_as_the_budget() {
        let number = |b: &[u8]| u32::from_le_bytes(b[b.len() - 4..].try_into().unwrap());
        for (at, old, new) in ROOM {
            assert_eq!(number(new), 2 * number(old), "{at:#x}");
            assert_eq!(new[..new.len() - 4], old[..old.len() - 4]);
            assert_eq!(QUALITY[at - QUALITY_AT..][..old.len()], *old);
        }
    }

    #[test]
    fn the_changes_fit_and_do_not_touch_each_other() {
        let mut all = changes();
        assert!(
            all.iter()
                .all(|(_, old, new)| old.len() == new.len() && old != new)
        );
        all.sort_by_key(|c| c.0);
        assert!(all.windows(2).all(|w| w[0].0 + w[0].1.len() <= w[1].0));
        // `mov ecx, [rip+d32]` reads the number that `shrx ecx, [rip+d32], eax` read.
        let to = |b: &[u8], end: usize| {
            BUDGET_AT + end + u32::from_le_bytes(b[end - 4..end].try_into().unwrap()) as usize
        };
        assert_eq!(to(&BUDGET_NEW, 6), to(&BUDGET, 13));
        assert_eq!(to(&BUDGET, 13), 0x840_d924);
        // Both jumps land on instructions of the block.
        assert_eq!(
            (10 + BUDGET_NEW[9] as usize, 14 + BUDGET_NEW[13] as usize),
            (14, 16)
        );
    }

    #[test]
    fn another_build_is_left_alone() {
        let mut image = vec![0xccu8; 0x503_c000];
        let has = |image: &[u8]| known(|at, len| image.get(at..at + len));
        assert!(!has(&image));
        image[QUALITY_AT..][..QUALITY.len()].copy_from_slice(&QUALITY);
        for (at, old, _) in changes() {
            image[at..][..old.len()].copy_from_slice(old);
        }
        assert!(!has(&image), "without who makes and guards the buffers");
        for (at, code) in MADE.iter().chain(&LIMITS) {
            image[*at..][..code.len()].copy_from_slice(code);
        }
        assert!(has(&image));
        let guards = MADE.iter().chain(&LIMITS).map(|(at, _)| *at);
        for at in [QUALITY_AT + 0x79, BUDGET_AT, SHARE_AT + 22]
            .into_iter()
            .chain(guards)
        {
            image[at] ^= 1;
            assert!(!has(&image), "{at:#x}");
            image[at] ^= 1;
        }
        assert!(!has(&image[..SHARE_AT + 4]));
    }
}
