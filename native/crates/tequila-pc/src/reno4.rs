//! Shared mqhaji RenoDX.4 controls and the Native display adapter.
include!("../../../../shaders/reno4/control.rs");

fn display_gamut() -> Option<[f32; 9]> { crate::render::hdr::gamut() }
