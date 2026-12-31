//! Exposure compensation for the upscaled Native pixel pass. Reported and tested by zadyma on RX 6800.
//! Independent of the bent-cone compute shader. See shaders/programs/build_night_shadows.py.
use super::super::{card, compiled, light};

pub(super) const PASS: u64 = 0x7c64_9c42_2f62_08e4;
pub(super) const DXIL: &[u8] = include_bytes!("../../../shaders/programs/7c649c422f6208e4.pixel.dxil");

// Match both the packed bindings and the exact program tested. Leave newer packs alone.
const BINDINGS: &str = "63f8de29dd4aaf18430231d258b31b5c3ebdfe13ca7ee9a85355d8f248b1a782";
const ORIGINAL: &str = "55d5bef222dcdbe7be1c0fd7539712485269872b21295849cda88f7cc99daf2b";

pub(super) fn compatible(bindings: &[u8], code: &[u8]) -> bool {
    blake3::hash(bindings).to_hex().as_str() == BINDINGS && blake3::hash(code).to_hex().as_str() == ORIGINAL
}

/// `LARP_RDNA2_NIGHT_SHADOWS=0`: the pack's own runs, to compare.
pub(super) fn enabled() -> bool {
    enabled_for(card::shadow_gpu(), light::rays(), super::super::dlss_inputs::says("LARP_RDNA2_NIGHT_SHADOWS"))
}

fn enabled_for(eligible: bool, rays: bool, allowed: bool) -> bool {
    eligible && rays && allowed
}

pub(super) fn named(base: compiled::Name, enabled: bool) -> compiled::Name {
    if !enabled {
        return base;
    }
    let key = compiled::name(base, &PASS.to_le_bytes());
    compiled::name(compiled::name(key, ORIGINAL.as_bytes()), blake3::hash(DXIL).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_program_has_a_separate_key_and_rejects_unknown_packs() {
        let base = compiled::NAMELESS;
        assert_eq!(named(base, false), base);
        assert_ne!(named(base, true), base);
        assert!(!compatible(&[], DXIL));
        assert_eq!(&DXIL[..4], b"DXBC");
    }

    #[test]
    fn night_program_honors_gpu_rt_and_rollback_switch() {
        use super::super::super::dlss_inputs::unless_off;
        assert!(enabled_for(true, true, unless_off(None)));
        assert!(enabled_for(true, true, unless_off(Some("1"))));
        for off in ["0", "off", "false", "no", " OFF "] {
            assert!(!enabled_for(true, true, unless_off(Some(off))), "{off}");
        }
        assert!(!enabled_for(true, false, true));
        assert!(!enabled_for(false, true, true));
    }

    #[test]
    #[ignore = "requires a matching Native render.pack"]
    fn night_program_matches_original_pack() {
        use super::super::{Pack, Stage, USUAL, tests::real};
        let pack = Pack::open(&real()).unwrap();
        let entry = pack.entry((PASS, Stage::Pixel, USUAL)).unwrap();
        let bindings = pack.binding_bytes(entry);
        let code = pack.code(entry);
        assert!(compatible(bindings, &code));
        assert!(!compatible(&[], &code));
        assert!(!compatible(bindings, DXIL));
    }
}
