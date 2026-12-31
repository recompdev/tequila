//! A guard for the supported build against a vehicle whose model information is gone, in the title's vehicle search.
//!
//! The search behind GET_CLOSEST_VEHICLE (and the title's own scripts' searches) asks of each vehicle it looks at
//! (`+0x4beba70`) for its model's information (`+0x4bebb5b: call +0x4da10f0` with the model index at `+0x9c`) and reads
//! `+0x650` of it at once. When the model has just been let go (traffic streamed out around a moving player), the
//! lookup gives null and the title faults with `0xc0000005 (read 0x650)` at `+0x4bebb60`: three times in three
//! searches 5 to 20 s after a scene put the player on a busy road (2026-12-28).
//!
//! This passes such a vehicle over instead, as the search passes over one it does not want (`+0x4bebbb1`, false).
//! Off with `LARP_VEHICLE_SEARCH_GUARD=0`. RVAs are from the preferred base `0x140000000`; the image's BLAKE3 hash is
//! checked, and the bytes of the site before anything is written.

/// The first 16 hex digits of the supported build's BLAKE3 hash.
const KNOWN_BUILD: &str = "b99f876b74d4a77f";

/// `mov rax, [rax+0x650]`, just after the model information is looked up.
const READ: usize = 0x04be_bb60;
const READ_OLD: [u8; 7] = [0x48, 0x8b, 0x80, 0x50, 0x06, 0x00, 0x00];
/// Stand-in: no model information, or none at `+0x650` of it (read at `+0x4bebb67` next), passes the vehicle over (the
/// return goes to `+0x4bebbb1`, 0x4c past the return address `+0x4bebb65`); anything else reads on as before.
///
/// ```text
/// test rax, rax; jz skip
/// mov rax, [rax+0x650]
/// test rax, rax; jz skip
/// ret
/// skip: add qword [rsp], 0x4c; ret
/// ```
const READ_STUB: [u8; 24] = [
    0x48, 0x85, 0xc0, 0x74, 0x0d, 0x48, 0x8b, 0x80, 0x50, 0x06, 0x00, 0x00, 0x48, 0x85, 0xc0, 0x74, 0x01, 0xc3, 0x48,
    0x83, 0x04, 0x24, 0x4c, 0xc3,
];

fn guard_enabled(raw: Option<&str>) -> bool {
    !raw.is_some_and(|v| v.trim() == "0")
}

/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub(super) unsafe fn install(blake3_hex: &str, base: usize) {
    if !guard_enabled(std::env::var("LARP_VEHICLE_SEARCH_GUARD").ok().as_deref()) {
        return;
    }
    if !blake3_hex.to_ascii_lowercase().starts_with(KNOWN_BUILD) {
        return;
    }
    // SAFETY: the caller's promise; `call_stub` checks the site's bytes against the disassembly before it writes.
    match unsafe { larp_loader::call_stub(base + READ, &READ_OLD, &READ_STUB) } {
        Ok(()) => tracing::info!(
            "vehicle search guard: a vehicle whose model information is gone is passed over (LARP_VEHICLE_SEARCH_GUARD=0 turns it off)"
        ),
        Err(e) => tracing::warn!(?e, "vehicle search guard: not installed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stub_jumps_land_where_they_should() {
        // first jz: from 5 to the skip at 18; second: from 17 to 18
        assert_eq!(READ_STUB[4] as usize, 18 - 5);
        assert_eq!(READ_STUB[16] as usize, 18 - 17);
        assert_eq!(&READ_STUB[18..], &[0x48, 0x83, 0x04, 0x24, 0x4c, 0xc3]);
        // the skip lands on the search's "not this one" (+0x4bebbb1) from the return address (the site + 5)
        assert_eq!(READ + 5 + 0x4c, 0x04be_bbb1);
        assert_eq!(&READ_STUB[5..12], &READ_OLD);
    }

    #[test]
    fn on_unless_zero() {
        assert!(guard_enabled(None));
        assert!(!guard_enabled(Some("0")));
    }
}
