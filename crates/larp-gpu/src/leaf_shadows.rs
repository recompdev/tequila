//! `LARP_PRO_LEAF_SHADOWS=1` (off by default): the sun's ray-traced shadows of leaves as on the PS5 Pro (`Ememas07/tequila` #76 by 3DpCode, after
//! AyyLMAO's reading of the console's programs, GPL-3.0-or-later).
//!
//! Twenty programs built into the executable (`shaders/leaf-shadows`, made by its `build.py`) stand for those of the same names in Tequila's own
//! `shader-replace` folder, which stays as it is. A folder of the player's own is left alone, and so are the raw versions for Ray Reconstruction.
use std::sync::OnceLock;

const SWITCH: &str = "LARP_PRO_LEAF_SHADOWS";

pub(crate) static LEAVES: [(u64, &[u8]); 20] = [
    (0x1250_dc06_56b3_c091, include_bytes!("../../../shaders/leaf-shadows/classic/1250dc0656b3c091.compute.dxil")),
    (0x2219_25bf_9ed4_e06e, include_bytes!("../../../shaders/leaf-shadows/classic/221925bf9ed4e06e.compute.dxil")),
    (0x22f3_f0f7_4693_bff9, include_bytes!("../../../shaders/leaf-shadows/classic/22f3f0f74693bff9.compute.dxil")),
    (0x43ce_3255_529b_200a, include_bytes!("../../../shaders/leaf-shadows/classic/43ce3255529b200a.compute.dxil")),
    (0x534b_3645_dd34_4ab2, include_bytes!("../../../shaders/leaf-shadows/classic/534b3645dd344ab2.compute.dxil")),
    (0x693d_1d78_7d4a_22eb, include_bytes!("../../../shaders/leaf-shadows/classic/693d1d787d4a22eb.compute.dxil")),
    (0x7ec1_22fc_9eed_f367, include_bytes!("../../../shaders/leaf-shadows/classic/7ec122fc9eedf367.compute.dxil")),
    (0x8137_8347_8ebb_80e6, include_bytes!("../../../shaders/leaf-shadows/classic/813783478ebb80e6.compute.dxil")),
    (0x8816_46f6_29ed_5b13, include_bytes!("../../../shaders/leaf-shadows/classic/881646f629ed5b13.compute.dxil")),
    (0x9701_445d_b7a7_e2f9, include_bytes!("../../../shaders/leaf-shadows/classic/9701445db7a7e2f9.compute.dxil")),
    (0x9ad3_5778_22ed_8af2, include_bytes!("../../../shaders/leaf-shadows/classic/9ad3577822ed8af2.compute.dxil")),
    (0xa41f_0b55_3a07_e79d, include_bytes!("../../../shaders/leaf-shadows/classic/a41f0b553a07e79d.compute.dxil")),
    (0xa96b_b7e1_9625_fc8d, include_bytes!("../../../shaders/leaf-shadows/classic/a96bb7e19625fc8d.compute.dxil")),
    (0xb1e1_f8b5_8b12_a8bb, include_bytes!("../../../shaders/leaf-shadows/classic/b1e1f8b58b12a8bb.compute.dxil")),
    (0xc2d3_fdef_fa83_9418, include_bytes!("../../../shaders/leaf-shadows/classic/c2d3fdeffa839418.compute.dxil")),
    (0xd50c_03da_6d93_5d87, include_bytes!("../../../shaders/leaf-shadows/classic/d50c03da6d935d87.compute.dxil")),
    (0xe9c3_9e7e_fe3c_508d, include_bytes!("../../../shaders/leaf-shadows/classic/e9c39e7efe3c508d.compute.dxil")),
    (0xf656_e96a_62bb_116b, include_bytes!("../../../shaders/leaf-shadows/classic/f656e96a62bb116b.compute.dxil")),
    (0xfb51_5ca9_5d69_4c18, include_bytes!("../../../shaders/leaf-shadows/classic/fb515ca95d694c18.compute.dxil")),
    (0xffd9_788b_a9fe_c033, include_bytes!("../../../shaders/leaf-shadows/classic/ffd9788ba9fec033.compute.dxil")),
];

fn on(said: &str) -> bool {
    matches!(said.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

pub(crate) fn asked() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| std::env::var(SWITCH).is_ok_and(|v| on(&v)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn off_unless_asked_for() {
        assert!(["1", " On ", "true", "yes"].iter().all(|v| super::on(v)));
        assert!(!["", "0", "off", "false", "no", "2"].iter().any(|v| super::on(v)));
    }
}
