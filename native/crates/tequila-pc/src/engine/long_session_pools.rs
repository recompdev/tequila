// SPDX-License-Identifier: GPL-3.0-or-later
//! Batch context headroom from EngineHook and EngineHook-Revamped (title-capacity.toml).
//!
//! The other four pool lookups already match Darner and Revamped. object_room gives
//! 3,000 world objects and 60,000 named things. job_room gives 4x jobs (at most
//! 2,000) and waited jobs (0x1fffd), never shrinking the configured counts.
//! title_cap_eh already enlarges the draw record region. Do not install a second
//! allocator or retirement clock. field::pressure_trim and files_card::release_empty
//! return empty heaps under pressure after the renderer's own retirement checks.
//!
//! jobpool owns the size lookup, wait handler and sampler. Only its *default*
//! result for the documented three-context configuration changes here, from
//! 3 x 4 to 16 (four extra 0x9660-byte contexts). LARP_PC_LONG_SESSION_POOLS=0
//! leaves that path alone, as does any explicit LARP_JOBPOOL_SCALE.

use super::{image, jobpool, title_code::Site};

// mov r8d, 2b868553h (pool name); mov r9d, 1 (fallback); load table and length;
// call the pool lookup at +50cef40. The fallback is not the configured count.
const LOOKUP: Site = Site {
    at: 0x05AD_A14D,
    bytes: &[
        0x41, 0xB8, 0x53, 0x85, 0x86, 0x2B, 0x41, 0xB9, 1, 0, 0, 0, 0x48, 0x8B, 0x48, 8, 0x8B, 0x50, 0x10, 0xE8, 0xDB, 0x4D, 0x5F, 0xFF,
    ],
};
// xor ecx, ecx; mov dl, 5; mov esi, eax. ESI supplies the constructor's count.
const COUNT: Site = Site {
    at: 0x05AD_A165,
    bytes: &[0x31, 0xC9, 0xB2, 5, 0x89, 0xC6],
};

fn matches(hash: &str, base: usize) -> bool {
    hash == image::BUILD && image::matches(base, LOOKUP.at, LOOKUP.bytes) && image::matches(base, COUNT.at, COUNT.bytes)
}

fn stub() -> Vec<u8> {
    // cmp eax, 12; jne original; mov eax, 16. The original xor restores the flags.
    let mut code = vec![0x83, 0xF8, 12, 0x75, 5, 0xB8, 16, 0, 0, 0];
    code.extend_from_slice(COUNT.bytes);
    code.push(0xC3);
    code
}

/// # Safety
/// As for engine::install. No other writer may change the lookup during installation.
pub(super) unsafe fn install(hash: &str, base: usize) {
    let enabled = super::enabled("LARP_PC_LONG_SESSION_POOLS");
    let explicit_scale = std::env::var_os("LARP_JOBPOOL_SCALE").is_some();
    let retail = eligible(enabled, explicit_scale).then(|| matches(hash, base));
    jobpool::install(hash, base);
    let Some(retail) = retail else { return };
    // Only jobpool could have retargeted the verified call between these reads.
    // If the near allocation failed, leave even a raw title count of 12 alone.
    let mut call = [0; 5];
    if !retail || !image::read(base + COUNT.at - 5, &mut call) || call[0] != 0xE8 || LOOKUP.bytes.ends_with(&call) {
        tracing::warn!("job pool: leaving batch contexts unchanged, no verified default size hook");
        return;
    }
    // SAFETY: whole instructions immediately after the call, no interior branch
    // targets. The stub replays them and call_stub compares them again.
    match unsafe { larp_loader::call_stub(base + COUNT.at, COUNT.bytes, &stub()) } {
        Ok(()) => tracing::info!("job pool: a default scaled count of 12 becomes 16 batch contexts"),
        Err(why) => tracing::warn!("job pool: keeping the existing batch count: {why}"),
    }
}

fn eligible(enabled: bool, explicit_scale: bool) -> bool {
    enabled && !explicit_scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::title_code::image::Image;

    #[test]
    fn rollback_and_explicit_scales_always_keep_the_original_policy() {
        assert!(!eligible(false, false));
        assert!(!eligible(true, true));
        assert!(!eligible(false, true));
        assert!(eligible(true, false));
    }

    #[test]
    fn requires_the_exact_pool_name_lookup_and_consumer() {
        let image = Image::new(&[&LOOKUP, &COUNT]);
        assert_eq!(LOOKUP.at + LOOKUP.bytes.len(), COUNT.at);
        assert!(matches(image::BUILD, image.base));
        assert!(!matches("another build", image.base));
        assert!(!matches(image::BUILD, 0));
        assert!(!matches(image::BUILD, usize::MAX));
        for site in [LOOKUP, COUNT] {
            for (i, &byte) in site.bytes.iter().enumerate() {
                image.write(site.at + i, &[byte ^ 1]);
                assert!(!matches(image::BUILD, image.base), "accepted +{:#x}", site.at + i);
                image.write(site.at + i, &[byte]);
            }
        }
    }

    #[test]
    fn only_the_default_scaled_three_contexts_gain_room() {
        let image = Image::new(&[]);
        // Save RSI, pass ECX in EAX, call the stub, return ESI and restore RSI.
        let mut code = vec![0x56, 0x89, 0xC8, 0xE8, 4, 0, 0, 0, 0x89, 0xF0, 0x5E, 0xC3];
        code.extend(stub());
        image.write(0, &code);
        // SAFETY: the test's own leaf code above implements this ABI.
        let run: extern "system" fn(u32) -> u32 = unsafe { std::mem::transmute(image.base) };
        for n in [0, 1, 3, 4, 8, 11, 12, 13, 16, 20, 4096, u32::MAX] {
            assert_eq!(run(n), if n == 12 { 16 } else { n });
        }
    }

    #[test]
    #[ignore = "requires TEQUILA_TEST_PROGRAM, no title code runs"]
    fn retail_pool_calls_and_context_consumer() {
        let laid = crate::engine::program_tests::lay_out();
        assert!(matches(image::BUILD, laid.base));
        for (at, bytes) in [
            (0x05BB_10E0, [0xE8, 0x5B, 0xDE, 0x51, 0xFF]),
            (0x05DC_1020, [0xE8, 0x1B, 0xDF, 0x30, 0xFF]),
            (0x05B7_B100, [0xE8, 0x3B, 0x3E, 0x55, 0xFF]),
            (0x05B7_B080, [0xE8, 0xBB, 0x3E, 0x55, 0xFF]),
        ] {
            assert!(image::matches(laid.base, at, &bytes), "+{at:#x}");
        }
    }
}
