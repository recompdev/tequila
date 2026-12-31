// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from mqhaji/larp-more-better v0.8.1-renodx.4, hdr.rs and tonemap.rs.
// Neither the display query nor a mutex belongs on the steady-state draw path.
use std::sync::{
    OnceLock,
    atomic::{AtomicU32, Ordering::Relaxed},
};
const INHERIT: u32 = f32::NAN.to_bits();
static LIVE: [AtomicU32; 36] = [const { AtomicU32::new(INHERIT) }; 36];
static AUTO: OnceLock<[f32; 9]> = OnceLock::new();

static VIGNETTE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn master_vignette(kept: bool) {
    VIGNETTE.store(kept, Relaxed);
}

fn auto_matrix() -> &'static [f32; 9] {
    if let Some(m) = AUTO.get() { return m; }
    match display_gamut() {
        Some(m) => AUTO.get_or_init(|| m),
        None => &GAMUT_BT2020,
    }
}

pub fn effective_peak(fallback: f32) -> f32 {
    read(1, fallback).clamp(48., 10000.)
}

pub fn primaries() -> [[f64; 2]; 3] {
    let m = match gamut_target() {
        1 => &GAMUT_DCI_P3,
        2 => &GAMUT_BT2020,
        _ => auto_matrix(),
    };
    std::array::from_fn(|i| {
        let scale = f64::from(m[i]+m[i+3]+m[i+6]);
        [f64::from(m[i])/scale, f64::from(m[i+3])/scale]
    })
}

pub fn set(field: usize, value: Option<f32>) {
    let Some(slot) = LIVE.get(field) else { return };
    let value = value.filter(|v| v.is_finite()).map(|v| match field {
        0 => v.round().clamp(0., 4.),
        1 if v > 0. => v.clamp(48., 10000.),
        1 => f32::NAN,
        2 | 13 => v.clamp(48., 500.),
        4..=8 => v.clamp(0., 2.),
        12 => v.round().clamp(0., 2.),
        _ => v.clamp(0., 1.),
    });
    slot.store(value.map(f32::to_bits).unwrap_or(INHERIT), Relaxed);
}

fn read(field: usize, fallback: f32) -> f32 {
    let v = f32::from_bits(LIVE[field].load(Relaxed));
    if v.is_finite() { v } else { fallback }
}

pub fn mapper() -> u32 {
    read(0, 0.) as u32
}
pub fn gamut_target() -> u32 {
    read(12, 0.) as u32
}

pub fn constants(active: bool, peak: f32, paper: f32, ui: f32) -> [u32; 36] {
    if !active {
        return [0; 36];
    }
    let mut v = [0f32; 36];
    v[0] = mapper() as f32;
    v[1] = effective_peak(peak);
    v[2] = read(2, paper).clamp(48., 500.);
    for i in [
        4usize, 5, 6, 7, 8, 9, 10, 11, 14, 27, 28, 29, 30, 31, 32, 33,
    ] {
        v[i] = read(i, if matches!(i, 9 | 10) { 0. } else { 1. });
    }
    v[12] = gamut_target() as f32;
    v[13] = ui.clamp(48., 500.);
    v[15] = 1.;
    let m = match v[12] as u32 {
        1 => &GAMUT_DCI_P3,
        2 => &GAMUT_BT2020,
        _ => auto_matrix(),
    };
    v[16..24].copy_from_slice(&m[..8]);
    if !VIGNETTE.load(Relaxed) { v[14] = 0.; }
    v[25] = f32::from((v[14] - 1.).abs() > 0.001);
    v[26] = m[8];
    v.map(f32::to_bits)
}

#[cfg(test)]
mod reno4_layout_tests {
    use super::*;
    #[test]
    fn reno4_reference_layout_and_independent_hud() {
        assert_eq!(constants(false, 1000., 203., 178.), [0; 36]);
        let a = constants(true, 446., 203., 48.);
        let mut b = constants(true, 446., 203., 500.);
        assert_eq!(b[13], 500f32.to_bits());
        b[13] = a[13];
        assert_eq!(a, b);
        assert!(f32::from_bits(a[26]) > 0.5);
        assert_eq!(a[15], 1f32.to_bits());
        assert_eq!(a[24], 0);
        assert_eq!(a[34..], [0; 2]);
    }
    #[test]
    fn reno4_edid_gamuts() {
        let p3 = matrix([0.680, 0.320], [0.265, 0.690], [0.150, 0.060])
            .expect("valid DCI-P3 primaries");
        // Display P3 red [0.680, 0.320] sits slightly outside the BT.2020 R-G edge
        // (cb â‰ˆ -0.0053), so clamping to BT.2020 shifts M[0] by ~2.4e-4 and M[6]/M[8] by ~1.3e-3.
        for (got, want) in p3.iter().zip(GAMUT_DCI_P3.iter()) {
            assert!((got - want).abs() < 2e-3, "DCI-P3 mismatch: got {got}, want {want}");
        }

        let bt2020 = matrix([0.708, 0.292], [0.170, 0.797], [0.131, 0.046])
            .expect("valid BT.2020 primaries");
        for (got, want) in bt2020.iter().zip(GAMUT_BT2020.iter()) {
            assert!((got - want).abs() < 1e-4, "BT.2020 mismatch: got {got}, want {want}");
        }

        // Wider-than-BT.2020 primaries clamp cleanly and keep D65 white balanced.
        let wide = matrix([0.730, 0.265], [0.120, 0.850], [0.100, 0.020])
            .expect("wide primaries clamp to BT.2020");
        let wx = wide[0] + wide[1] + wide[2];
        let wy = wide[3] + wide[4] + wide[5];
        let wz = wide[6] + wide[7] + wide[8];
        assert!((wx - 0.9504559).abs() < 1e-4, "wx={wx}");
        assert!((wy - 1.0).abs() < 1e-4, "wy={wy}");
        assert!((wz - 1.0890578).abs() < 1e-4, "wz={wz}");

        // Invalid, degenerate, and NaN primaries return None.
        assert_eq!(matrix([f32::NAN, 0.3], [0.26, 0.69], [0.15, 0.06]), None);
        assert_eq!(matrix([0.4, 0.3], [0.26, 0.69], [0.15, 0.06]), None);
        assert_eq!(matrix([0.68, 0.32], [0.68, 0.32], [0.15, 0.06]), None);
        assert_eq!(matrix([0.7, 0.4], [0.26, 0.69], [0.15, 0.06]), None);
    }
}

/// Standard D65-balanced target gamut RGB-to-XYZ matrices (row-major).
pub const GAMUT_DCI_P3: [f32; 9] = [
    0.4865709486,
    0.2656676932,
    0.1982172852,
    0.2289745641,
    0.6917385218,
    0.0792869141,
    0.0000000000,
    0.0451133819,
    1.0439443689,
];

pub const GAMUT_BT2020: [f32; 9] = [
    0.6369580483,
    0.1446169036,
    0.1688809752,
    0.2627002120,
    0.6779980715,
    0.0593017165,
    0.0000000000,
    0.0280726930,
    1.0609850577,
];

fn clamp_xy_to_bt2020(xy: [f32; 2]) -> [f64; 2] {
    let x = f64::from(xy[0]) / f64::from(xy[1]);
    let y = 1.0;
    let z = (1.0 - f64::from(xy[0]) - f64::from(xy[1])) / f64::from(xy[1]);
    let cr = (1.7166511880 * x - 0.3556707838 * y - 0.2533662814 * z).max(0.0);
    let cg = (-0.6666843518 * x + 1.6164812366 * y + 0.0157685458 * z).max(0.0);
    let cb = (0.0176398574 * x - 0.0427706133 * y + 0.9421031212 * z).max(0.0);
    let cx = 0.6369580483 * cr + 0.1446169036 * cg + 0.1688809752 * cb;
    let cy = 0.2627002120 * cr + 0.6779980715 * cg + 0.0593017165 * cb;
    let cz = 0.0280726930 * cg + 1.0609850577 * cb;
    let sum = cx + cy + cz;
    [cx / sum, cy / sum]
}

fn validate_and_clamp_edid_primaries(
    r: [f32; 2],
    g: [f32; 2],
    b: [f32; 2],
) -> Option<[[f64; 2]; 3]> {
    let is_valid_xy = |xy: [f32; 2]| {
        xy[0].is_finite()
            && xy[1].is_finite()
            && xy[0] > 0.0
            && xy[0] < 1.0
            && xy[1] > 0.0
            && xy[1] < 1.0
            && (xy[0] + xy[1]) <= 1.0
    };
    if !is_valid_xy(r)
        || !is_valid_xy(g)
        || !is_valid_xy(b)
        || r[0] <= 0.5
        || r[1] <= 0.2
        || g[1] <= 0.5
        || b[0] >= 0.25
        || b[1] <= 0.01
        || b[1] >= 0.2
    {
        return None;
    }
    let area = 0.5 * ((g[0] - r[0]) * (b[1] - r[1]) - (b[0] - r[0]) * (g[1] - r[1])).abs();
    if area <= 0.05 {
        return None;
    }
    Some([
        clamp_xy_to_bt2020(r),
        clamp_xy_to_bt2020(g),
        clamp_xy_to_bt2020(b),
    ])
}

/// Computes a D65-balanced target RGB-to-XYZ matrix from EDID display primaries,
/// clamping each primary into the BT.2020 triangle so Auto (EDID) never produces
/// out-of-gamut output values. Returns `None` if the primaries are invalid or degenerate.
pub fn matrix(r: [f32; 2], g: [f32; 2], b: [f32; 2]) -> Option<[f32; 9]> {
    let [rc, gc, bc] = validate_and_clamp_edid_primaries(r, g, b)?;

    let primaries: [f64; 9] = [
        rc[0] / rc[1],
        gc[0] / gc[1],
        bc[0] / bc[1],
        1.0,
        1.0,
        1.0,
        (1.0 - rc[0] - rc[1]) / rc[1],
        (1.0 - gc[0] - gc[1]) / gc[1],
        (1.0 - bc[0] - bc[1]) / bc[1],
    ];
    let (xr, xg, xb) = (primaries[0], primaries[1], primaries[2]);
    let (zr, zg, zb) = (primaries[6], primaries[7], primaries[8]);
    let c00 = zb - zg;
    let c01 = zr - zb;
    let c02 = zg - zr;
    let c10 = xb * zg - xg * zb;
    let c11 = xr * zb - xb * zr;
    let c12 = xg * zr - xr * zg;
    let c20 = xg - xb;
    let c21 = xb - xr;
    let c22 = xr - xg;
    let det = xr * c00 + xg * c01 + xb * c02;
    let inv_det = if det != 0.0 { 1.0 / det } else { 0.0 };
    const D65_XYZ: [f64; 3] = [0.9504559271, 1.0000000001, 1.0890577507];
    let scale = [
        (c00 * D65_XYZ[0] + c10 * D65_XYZ[1] + c20 * D65_XYZ[2]) * inv_det,
        (c01 * D65_XYZ[0] + c11 * D65_XYZ[1] + c21 * D65_XYZ[2]) * inv_det,
        (c02 * D65_XYZ[0] + c12 * D65_XYZ[1] + c22 * D65_XYZ[2]) * inv_det,
    ];
    let mut out = [0.0f32; 9];
    for row in 0..3 {
        for col in 0..3 {
            let idx = row * 3 + col;
            out[idx] = (primaries[idx] * scale[col]) as f32;
        }
    }
    Some(out)
}
