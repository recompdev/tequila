//! A guard for the supported build against a road junction that is gone while a vehicle still drives towards it.
//!
//! The title's vehicle AI asks how far a vehicle is from its junction and when it will be there (`+0x4f4a2f0`). For
//! that it looks up the entrance the vehicle takes (`+0x4f4a770`), which gives null when the junction is no longer
//! loaded. The other callers test for null; the four calls in this function do not, and read `+0x8c` of the entrance at
//! once. When the junctions around the old place are let go after the player is put somewhere else, a job that had
//! seen the junction just before ends the game: `0xc0000005 (read 0x8c)` at `+0x4f4a401`, up to 5 s after the move
//! (three times on 2026-12-30, in v0.8.2 and in v1.0.0).
//!
//! With no entrance, this goes where the function itself goes for a vehicle that has none (`[entry+0xc9] == 0xff`), or
//! to its "not known" (false). Off with `LARP_JUNCTION_GUARD=0`. RVAs are from the preferred base `0x140000000`; the
//! image's BLAKE3 hash is checked, and the bytes of all four sites before anything is written there.

/// The first 16 hex digits of the supported build's BLAKE3 hash.
const KNOWN_BUILD: &str = "b99f876b74d4a77f";

/// One read of `[rax+0x8c]`, `rax` being the entrance just looked up.
struct Site {
    at: usize,
    old: [u8; 8],
    /// Where the function goes on without an entrance.
    without: usize,
}

const SITES: [Site; 4] = [
    // vdivss xmm0, xmm0, [rax+0x8c]: the time to a junction whose distance is known. The time stays as the caller set it.
    Site {
        at: 0x04f4_a401,
        old: [0xc5, 0xfa, 0x5e, 0x80, 0x8c, 0, 0, 0],
        without: 0x04f4_a419,
    },
    // vsubss xmm6, xmm6, [rax+0x8c]: the distance of a vehicle not yet on its way in. False.
    Site {
        at: 0x04f4_a598,
        old: [0xc5, 0xca, 0x5c, 0xb0, 0x8c, 0, 0, 0],
        without: 0x04f4_a4a3,
    },
    // vdivss xmm0, xmm0, [rax+0x8c]: the time to it, looked up anew. False.
    Site {
        at: 0x04f4_a5bb,
        old: [0xc5, 0xfa, 0x5e, 0x80, 0x8c, 0, 0, 0],
        without: 0x04f4_a4a3,
    },
    // vmovss xmm0, [rax+0x8c]: a vehicle at the first node of its way. As one without an entrance: true.
    Site {
        at: 0x04f4_a603,
        old: [0xc5, 0xfa, 0x10, 0x80, 0x8c, 0, 0, 0],
        without: 0x04f4_a742,
    },
];

/// Stand-in for the read at `site`. Nothing behind any of the four, on either way, uses the flags or `rax` as they were.
///
/// ```text
/// test rax, rax; jz none
/// <the read>; ret
/// none: add qword [rsp], without - (at + 5); ret
/// ```
fn stub(site: &Site) -> [u8; 23] {
    let mut code = [0u8; 23];
    code[..5].copy_from_slice(&[0x48, 0x85, 0xc0, 0x74, 0x09]);
    code[5..13].copy_from_slice(&site.old);
    code[13] = 0xc3;
    code[14..18].copy_from_slice(&[0x48, 0x81, 0x04, 0x24]);
    code[18..22].copy_from_slice(&(site.without as i32 - (site.at as i32 + 5)).to_le_bytes());
    code[22] = 0xc3;
    code
}

fn guard_enabled(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| v.trim() == "0")
}

/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(blake3_hex: &str, base: usize) {
    if !guard_enabled(std::env::var("LARP_JUNCTION_GUARD").ok().as_deref()) {
        return;
    }
    if !blake3_hex.to_ascii_lowercase().starts_with(KNOWN_BUILD) {
        return;
    }
    for site in &SITES {
        // SAFETY: the caller's promise; `call_stub` checks the site's bytes against the disassembly before it writes.
        // Each site stands on its own, and no branch enters one but at its first byte.
        if let Err(e) = unsafe { larp_loader::call_stub(base + site.at, &site.old, &stub(site)) } {
            tracing::warn!(?e, "junction guard: not installed at +{:#x}", site.at);
            return;
        }
    }
    tracing::info!(
        "junction guard: a vehicle whose junction is gone goes on without it (LARP_JUNCTION_GUARD=0 turns it off)"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stubs_read_as_before_or_go_on_without() {
        for site in &SITES {
            let code = stub(site);
            // The jump, taken from byte 5, lands on the `add` at 14; without it the old read runs and returns.
            assert_eq!(5 + code[4] as usize, 14);
            assert_eq!(code[5..13], site.old);
            assert_eq!((code[13], code[22]), (0xc3, 0xc3));
            // The call to the stub returns to the site + 5.
            let skip = i32::from_le_bytes(code[18..22].try_into().unwrap());
            assert_eq!(
                (site.at + 5).wrapping_add_signed(skip as isize),
                site.without
            );
            // Every read is of `[rax+0x8c]`.
            assert_eq!(site.old[4..], [0x8c, 0, 0, 0]);
        }
    }

    #[test]
    fn on_unless_zero() {
        assert!(guard_enabled(None));
        assert!(guard_enabled(Some("1")));
        assert!(!guard_enabled(Some("0")));
    }
}
