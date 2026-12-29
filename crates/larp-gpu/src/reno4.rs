//! Shared mqhaji RenoDX.4 controls and the Classic display adapter.
include!("../../../shaders/reno4/control.rs");

fn display_gamut() -> Option<[f32; 9]> { Some(crate::hdr::gamut().unwrap_or(GAMUT_BT2020)) }
