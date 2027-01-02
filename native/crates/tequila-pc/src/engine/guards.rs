//! Faults of the engine's that are put right as they happen, by the handler of crashes (`larp_loader`): nothing of its code is changed for them.
//! Each is on unless its variable turns it off, as in Tequila (`apps/larp/src/run.rs`).

use std::sync::Mutex;

fn off(name: &str) -> bool {
    is_off(std::env::var(name).ok().as_deref())
}

fn is_off(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "0")
}

pub(super) fn install(base: usize) {
    let build = crate::title::BUILD;
    // A mission's script that reads past what a parachute has.
    // (It takes one call of one mission, by its program, its place in it and its arguments.)
    if off("LARP_PARACHUTE_GUARD") {
        tracing::info!("the parachute mission's guard: off (LARP_PARACHUTE_GUARD=0)");
    } else {
        let on = larp_loader::enable_parachute_guard(build, base);
        tracing::info!("the parachute mission's guard: {}", if on { "on" } else { "not for this program" });
    }
    // A script that asks a field of no object. (A call on one: `larp_loader::answer_gone_objects`, from `start.rs`.)
    if off("LARP_SCRIPT_GUARD") {
        tracing::info!("a script's field of no object: left to crash (LARP_SCRIPT_GUARD=0)");
    } else {
        let on = larp_loader::enable_script_guard(build, base);
        tracing::info!("a script's field of no object: {}", if on { "reads as zero" } else { "left to crash, not for this program" });
        let on = larp_loader::enable_script_list_guard(build, base);
        tracing::info!("a script's entry of no list: {}", if on { "reads as zero" } else { "left to crash, not for this program" });
    }
    // Reads through nothing and stops where the engine has an answer of its own for "none" ([`larp_loader::title_faults_passed`]). (The group "halves" is
    // `broken_halves`'s.)
    let skip = std::env::var("LARP_FAULT_GUARD_SKIP").unwrap_or_default();
    if off("LARP_FAULT_GUARD") {
        tracing::info!("the engine: reads through nothing it has an answer for: left to crash (LARP_FAULT_GUARD=0)");
    } else {
        for (group, _) in larp_loader::TITLE_FAULTS.iter().filter(|(group, _)| *group != "halves") {
            if is_named(&skip, group) {
                tracing::info!("the engine: fault guard {group}: left to crash (LARP_FAULT_GUARD_SKIP)");
            } else {
                let on = larp_loader::enable_title_faults(group, build, base);
                tracing::info!("the engine: fault guard {group}: {}", if on { "on" } else { "left to crash, not for this program" });
            }
        }
        for name in skip.split(',').map(str::trim).filter(|name| !name.is_empty()) {
            if !larp_loader::TITLE_FAULTS.iter().any(|(group, _)| name.eq_ignore_ascii_case(group) && *group != "halves") {
                tracing::warn!("LARP_FAULT_GUARD_SKIP: {name:?} is no group of the fault guard");
            }
        }
    }
    // A query that resolves the player handle and reads `[rax+0x2b8]` without checking for NULL
    // (can fire before the world spawns when a host runs script hooks on the first tick).
    if build == crate::title::BUILD && !off("LARP_PED_FIELD_GUARD") {
        // SAFETY: by contract, before the title starts; `change` verifies all 23 original bytes first.
        match unsafe { super::change(base, PED_FIELD_AT, &PED_FIELD_HAS, &PED_FIELD_GETS, "a null-checked entity field read") } {
            Ok(()) => tracing::info!("the engine: entity field guard at +{PED_FIELD_AT:#x} in place"),
            Err(error) => tracing::warn!(%error, "the engine: skipping entity field guard"),
        }
    }
}

/// Whether `names` (with commas between them) has `name`.
fn is_named(names: &str, name: &str) -> bool {
    names.split(',').any(|n| n.trim().eq_ignore_ascii_case(name))
}

/// Whether to say a count that was last said at `said`: the first, and then each time it has doubled. (A load that finds no room stops at every update.)
fn doubled(said: u64, now: u64) -> bool {
    now > said && now >= 2 * said
}

/// Says what the handler of crashes let go on; it must not log itself. (At every picture, also before there is a world: that is when a start would hang.)
pub(crate) fn say_stops() {
    const GROUPS: usize = larp_loader::TITLE_FAULTS.len();
    static SAID: Mutex<[u64; GROUPS]> = Mutex::new([0; GROUPS]);
    let now = larp_loader::title_faults_passed();
    if now == [0; GROUPS] {
        return;
    }
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    for ((said, now), (group, what)) in said.iter_mut().zip(now).zip(larp_loader::TITLE_FAULTS) {
        if doubled(*said, now) {
            *said = now;
            tracing::warn!("the engine: {what} ({now} times so far; fault guard {group})");
        }
    }
}

const PED_FIELD_AT: usize = 0x020F_36D9;
const PED_FIELD_HAS: [u8; 23] = [
    0x8B, 0x80, 0xB8, 0x02, 0x00, 0x00, // mov eax, [rax+2b8h]
    0x48, 0x83, 0xC4, 0x30, // add rsp, 30h
    0x5E, // pop rsi
    0xC3, // ret
    0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, // padding
];
const PED_FIELD_GETS: [u8; 23] = [
    0x48, 0x85, 0xC0, // test rax, rax
    0x74, 0x06, // jz done (returns 0)
    0x8B, 0x80, 0xB8, 0x02, 0x00, 0x00, // mov eax, [rax+2b8h]
    0x48, 0x83, 0xC4, 0x30, // done: add rsp, 30h
    0x5E, // pop rsi
    0xC3, // ret
    0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, // padding
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ped_field_patch_returns_zero_on_null_and_field_otherwise() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree};
        let mut code = vec![0x56, 0x48, 0x83, 0xEC, 0x30, 0x48, 0x89, 0xC8]; // push rsi; sub rsp, 30h; mov rax, rcx
        code.extend(PED_FIELD_GETS);
        let mut obj = vec![0u8; 0x2C0];
        obj[0x2B8..0x2BC].copy_from_slice(&0x1234_5678u32.to_le_bytes());
        unsafe {
            let page = VirtualAlloc(std::ptr::null(), code.len(), MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            assert!(!page.is_null());
            page.cast::<u8>().copy_from_nonoverlapping(code.as_ptr(), code.len());
            let f: extern "system" fn(*const u8) -> u32 = std::mem::transmute(page);
            assert_eq!(f(std::ptr::null()), 0);
            assert_eq!(f(obj.as_ptr()), 0x1234_5678);
            VirtualFree(page, 0, MEM_RELEASE);
        }
    }

    #[test]
    fn a_guard_is_on_unless_its_variable_is_nought() {
        assert!(is_off(Some("0")) && is_off(Some(" 0 ")));
        assert!([None, Some(""), Some("1"), Some("00")].iter().all(|&v| !is_off(v)));
    }

    #[test]
    fn a_group_is_left_alone_by_its_name() {
        assert!(is_named(" Legs, ,job", "legs") && is_named("legs,job", "job"));
        assert!(!is_named("", "legs") && !is_named("leg", "legs"));
    }

    #[test]
    fn what_happens_at_every_picture_is_said_ever_more_seldom() {
        let mut said = 0;
        let told: Vec<u64> = (0..100).filter(|&n| doubled(said, n) && { said = n; true }).collect();
        assert_eq!(told, [1, 2, 4, 8, 16, 32, 64]);
    }

    /// The two places of scripts players' missions ended at: the load through an address as the console game begins, and the search for an entity whose
    /// model is not there, with its own way out. (`larp_loader`'s own tests have the faults.)
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_places_of_the_script_guard_are_in_the_program() {
        let laid = super::super::program_tests::lay_out();
        assert!(larp_loader::enable_script_guard(crate::title::BUILD, laid.base));
        for (rva, code) in [
            (0x3DE_39F1, &[0x3B, 0x50, 0x08, 0x73, 0x11, 0x0F, 0xAF, 0x50, 0x10][..]),
            (0x3DE_82F7, &[0x49, 0x83, 0x45, 0, 0xF8, 0xE9]),
            (0x3DE_5030, &[0x8B, 0x12, 0xE9]),
            (0x4AA_D563, &[0x49, 0x8B, 0x4E, 0x08, 0xE8, 0x14, 0x8D, 0x30, 0x00]),
            (0x4AA_D5E9, &[0x31, 0xED, 0x89, 0xE8, 0x48, 0x83, 0xC4, 0x78, 0x5B, 0x5D, 0x5F, 0x5E, 0x41, 0x5C, 0x41, 0x5D, 0x41, 0x5E, 0x41, 0x5F, 0xC3]),
        ] {
            // SAFETY: in the program just laid out.
            assert_eq!(unsafe { std::slice::from_raw_parts((laid.base + rva) as *const u8, code.len()) }, code, "+{rva:#x}");
        }
        assert!(!larp_loader::enable_script_guard("another build", laid.base));
        assert!(larp_loader::enable_script_list_guard(crate::title::BUILD, laid.base));
        assert!(!larp_loader::enable_script_list_guard("another build", laid.base));
        for (group, _) in larp_loader::TITLE_FAULTS {
            assert!(larp_loader::enable_title_faults(group, crate::title::BUILD, laid.base), "{group}");
            assert!(!larp_loader::enable_title_faults(group, "another build", laid.base));
        }
    }
}
