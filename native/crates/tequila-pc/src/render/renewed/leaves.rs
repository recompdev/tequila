//! `LARP_PRO_LEAF_SHADOWS` (off by default; set `1` to enable): the sun's ray-traced shadows of leaves as on the PS5 Pro (`Ememas07/tequila` #76 by 3DpCode, after
//! AyyLMAO's reading of the console's programs, GPL-3.0-or-later).
//!
//! They run in the place of the pack's own twenty (`shaders/leaf-shadows`, made by its `build.py`), so the pack stays as it is and so do
//! `shaders/replace` and `shaders/native-replace`. Only where the pack has ours for the title's, and what that one binds is the same.
//! The raw shadows of Ray Reconstruction ([`super::super::raw_shadows`]) are other programs, and stay.
use super::*;

const SWITCH: &str = "LARP_PRO_LEAF_SHADOWS";

/// By hash, rising.
static LEAVES: [(u64, &[u8]); 20] = [
    (0x1250_dc06_56b3_c091, include_bytes!("../../../../../../shaders/leaf-shadows/native/1250dc0656b3c091.compute.dxil")),
    (0x2219_25bf_9ed4_e06e, include_bytes!("../../../../../../shaders/leaf-shadows/native/221925bf9ed4e06e.compute.dxil")),
    (0x22f3_f0f7_4693_bff9, include_bytes!("../../../../../../shaders/leaf-shadows/native/22f3f0f74693bff9.compute.dxil")),
    (0x43ce_3255_529b_200a, include_bytes!("../../../../../../shaders/leaf-shadows/native/43ce3255529b200a.compute.dxil")),
    (0x534b_3645_dd34_4ab2, include_bytes!("../../../../../../shaders/leaf-shadows/native/534b3645dd344ab2.compute.dxil")),
    (0x693d_1d78_7d4a_22eb, include_bytes!("../../../../../../shaders/leaf-shadows/native/693d1d787d4a22eb.compute.dxil")),
    (0x7ec1_22fc_9eed_f367, include_bytes!("../../../../../../shaders/leaf-shadows/native/7ec122fc9eedf367.compute.dxil")),
    (0x8137_8347_8ebb_80e6, include_bytes!("../../../../../../shaders/leaf-shadows/native/813783478ebb80e6.compute.dxil")),
    (0x8816_46f6_29ed_5b13, include_bytes!("../../../../../../shaders/leaf-shadows/native/881646f629ed5b13.compute.dxil")),
    (0x9701_445d_b7a7_e2f9, include_bytes!("../../../../../../shaders/leaf-shadows/native/9701445db7a7e2f9.compute.dxil")),
    (0x9ad3_5778_22ed_8af2, include_bytes!("../../../../../../shaders/leaf-shadows/native/9ad3577822ed8af2.compute.dxil")),
    (0xa41f_0b55_3a07_e79d, include_bytes!("../../../../../../shaders/leaf-shadows/native/a41f0b553a07e79d.compute.dxil")),
    (0xa96b_b7e1_9625_fc8d, include_bytes!("../../../../../../shaders/leaf-shadows/native/a96bb7e19625fc8d.compute.dxil")),
    (0xb1e1_f8b5_8b12_a8bb, include_bytes!("../../../../../../shaders/leaf-shadows/native/b1e1f8b58b12a8bb.compute.dxil")),
    (0xc2d3_fdef_fa83_9418, include_bytes!("../../../../../../shaders/leaf-shadows/native/c2d3fdeffa839418.compute.dxil")),
    (0xd50c_03da_6d93_5d87, include_bytes!("../../../../../../shaders/leaf-shadows/native/d50c03da6d935d87.compute.dxil")),
    (0xe9c3_9e7e_fe3c_508d, include_bytes!("../../../../../../shaders/leaf-shadows/native/e9c39e7efe3c508d.compute.dxil")),
    (0xf656_e96a_62bb_116b, include_bytes!("../../../../../../shaders/leaf-shadows/native/f656e96a62bb116b.compute.dxil")),
    (0xfb51_5ca9_5d69_4c18, include_bytes!("../../../../../../shaders/leaf-shadows/native/fb515ca95d694c18.compute.dxil")),
    (0xffd9_788b_a9fe_c033, include_bytes!("../../../../../../shaders/leaf-shadows/native/ffd9788ba9fec033.compute.dxil")),
];

fn asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| {
        let asked = std::env::var(SWITCH).is_ok_and(|v| on(&v));
        if asked {
            tracing::info!("PC renderer: the sun's shadows of leaves are the PS5 Pro's ({SWITCH})");
        }
        asked
    })
}

/// The program for `hash`, of which a pack has `code`. `ours`: that is Tequila's, and the title's stands beside it.
pub(in super::super) fn of(hash: u64, stage: Stage, code: &[u8], ours: bool) -> Option<&'static [u8]> {
    of_with(hash, stage, code, ours, asked())
}

fn of_with(hash: u64, stage: Stage, code: &[u8], ours: bool, asked: bool) -> Option<&'static [u8]> {
    if !asked || !ours || stage != Stage::Compute {
        return None;
    }
    let new = LEAVES[LEAVES.binary_search_by_key(&hash, |l| l.0).ok()?].1;
    (traces(code) == traces(new) && declared(code)? == declared(new)?).then_some(new)
}

/// Another name with them, so that they are compiled before play.
pub(super) fn named(base: super::super::compiled::Name) -> super::super::compiled::Name {
    named_with(base, asked())
}

fn named_with(base: super::super::compiled::Name, asked: bool) -> super::super::compiled::Name {
    use super::super::compiled::name;
    if !asked {
        return base;
    }
    LEAVES.iter().fold(base, |of, (hash, code)| name(name(of, &hash.to_le_bytes()), blake3::hash(code).as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::super::super::pack::{Pack, TITLES, tests::real};
    use super::*;

    #[test]
    fn only_ours_gives_way_and_only_when_asked() {
        assert!(LEAVES.is_sorted_by(|a, b| a.0 < b.0));
        for (hash, code) in LEAVES {
            assert!(code.starts_with(b"DXBC") && word(code, 24).unwrap() as usize == code.len(), "{hash:016x}");
            assert!(traces(code) && !declared(code).unwrap().is_empty(), "{hash:016x}");
            assert_eq!(of_with(hash, Stage::Compute, code, true, true).unwrap().as_ptr(), code.as_ptr());
            assert!(of_with(hash, Stage::Compute, code, true, false).is_none(), "off");
            assert!(of_with(hash, Stage::Compute, code, false, true).is_none(), "the title's own");
            assert!(of_with(hash, Stage::Pixel, code, true, true).is_none());
            assert!(of_with(hash ^ 1, Stage::Compute, code, true, true).is_none());
            assert!(of_with(hash, Stage::Compute, b"no container", true, true).is_none());
            let mut other = code.to_vec();
            let psv = other.windows(4).position(|w| w == b"PSV0").unwrap() + 8;
            let list = psv + 4 + word(&other, psv).unwrap() as usize;
            other[list + 8 + 8] ^= 1;
            assert!(of_with(hash, Stage::Compute, &other, true, true).is_none(), "another binding");
        }
    }

    #[test]
    fn off_changes_no_name() {
        let base = named_without(None);
        assert_eq!(named_with(base, false), base);
        assert_ne!(named_with(base, true), base);
    }

    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn every_one_has_its_place_in_the_real_pack() {
        let pack = Pack::open(&real()).unwrap();
        for (hash, new) in LEAVES {
            assert!(pack.second(hash, Stage::Compute, TITLES).is_some(), "{hash:016x}: the title's beside ours");
            let program = pack.program(hash, Stage::Compute).unwrap();
            assert_eq!(declared(&program.code), declared(new), "{hash:016x}");
            assert!(of_with(hash, Stage::Compute, &program.code, true, true).is_some(), "{hash:016x}");
            assert!(of_with(hash, Stage::Compute, &program.code, true, false).is_none(), "{hash:016x}");
        }
    }
}
