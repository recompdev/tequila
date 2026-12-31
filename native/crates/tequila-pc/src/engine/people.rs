//! The per-frame pedestrian pass (+0x4EEBCB0) chooses bodies, faces and clothes using
//! four independent distance factors. Scale the fresh factors when the game loads them.
//! Leave the simulation distances, level capacities and hysteresis alone.
//!
//! Adapted from LarpSandwich Native by MochaMishu (engine/people.rs, GPL-3.0-or-later).
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};

use larp_game::hooks::Function;

/// push rsi; sub rsp, 20h; mov edx, [game mode]. The call at +0x2BC2DE4 rebuilds
/// all four visual factors from the mode's data, even on a reload of the same mode.
const LOAD: Function = Function { rva: 0x2BC_2DC0, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20, 0x8B, 0x15, 0x05, 0xEF, 0x68, 0x06], rip_relative: &[7] };
const DISTANCES: usize = 0x925_1B94;
const FACTORS: usize = 0x925_1C34;

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static BASE: AtomicUsize = AtomicUsize::new(0);
static SCALE: AtomicU32 = AtomicU32::new(1.0f32.to_bits());

fn scaled(distances: [f32; 4], factors: [f32; 4], scale: f32) -> Option<[f32; 4]> {
    let result = factors.map(|factor| factor * scale);
    let mut previous = 0.0;
    for (distance, factor) in distances.into_iter().zip(result) {
        let end = distance * factor;
        if distance <= 0.0 || !end.is_finite() || end <= 0.0 || end < previous {
            return None;
        }
        previous = end;
    }
    Some(result)
}

/// # Safety
/// The loader just initialized these aligned fields, which the engine reads whole.
unsafe fn loaded(base: usize, scale: f32) {
    // SAFETY: four contiguous f32s at each of the two verified offsets.
    let row = |at: usize| [0, 4, 8, 12].map(|offset| unsafe { AtomicU32::from_ptr((base + at + offset) as *mut u32) });
    let values = |cell: &AtomicU32| f32::from_bits(cell.load(Relaxed));
    let factors = row(FACTORS);
    let Some(new) = scaled(row(DISTANCES).map(values), factors.map(values), scale) else {
        tracing::warn!("the engine: invalid pedestrian LOD distances, keeping the loaded factors");
        return;
    };
    for (cell, value) in factors.into_iter().zip(new) {
        cell.store(value.to_bits(), Relaxed);
    }
}

extern "system" fn load() {
    // SAFETY: the original takes no arguments and neither caller uses its return value.
    let original: extern "system" fn() = unsafe { std::mem::transmute(ORIGINAL.load(Acquire)) };
    original();
    // SAFETY: the loader has returned and the verified image is still mapped.
    unsafe { loaded(BASE.load(Relaxed), f32::from_bits(SCALE.load(Relaxed))) };
}

/// # Safety
/// The verified image is mapped at base and no title code has run.
pub(super) unsafe fn install(base: usize, scale: f32) {
    if !(1.0..=2.0).contains(&scale) || scale == 1.0 {
        return;
    }
    BASE.store(base, Relaxed);
    SCALE.store(scale.to_bits(), Relaxed);
    // SAFETY: by contract. The loader compares the entry bytes before installing the hook.
    match unsafe { super::before(base, &LOAD, load as *const () as usize, &ORIGINAL, "pedestrian model distances") } {
        Ok(()) => tracing::info!("the engine: pedestrian model distances {scale}x"),
        Err(why) => tracing::warn!("{why}; keeping the engine's pedestrian model distances"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const METRES: [f32; 4] = [5.0, 20.0, 60.0, 70.0];

    #[test]
    fn visual_steps_follow_the_loaded_data() {
        assert_eq!(scaled(METRES, [1.0; 4], 1.5), Some([1.5; 4]));
        let own = [2.0, 0.75, 0.5, 1.0];
        assert_eq!(scaled(METRES, own, 2.0), Some([4.0, 1.5, 1.0, 2.0]));
        assert_eq!(scaled(METRES, own, 1.0), Some(own));
        // A mode may skip a level by giving adjacent levels the same end.
        assert_eq!(scaled(METRES, [4.0, 1.0, 1.0, 1.0], 1.5), Some([6.0, 1.5, 1.5, 1.5]));
    }

    #[test]
    fn invalid_or_overflowing_steps_reject_the_whole_row() {
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::MAX] {
            let mut row = [1.0; 4];
            row[3] = bad;
            assert_eq!(scaled(METRES, row, 2.0), None);
            assert_eq!(scaled(row, [1.0; 4], 2.0), None);
        }
        assert_eq!(scaled(METRES, [1.0, 1.0, 2.0, 1.0], 1.5), None);
    }

    #[test]
    fn a_reload_only_changes_the_four_new_visual_factors() {
        const AT: usize = (FACTORS - DISTANCES) / 4;
        // Include the neighboring simulation, capacity and hysteresis rows as sentinels.
        let mut data = [0x1234_5678u32; 80];
        data[..4].copy_from_slice(&METRES.map(f32::to_bits));
        let base = data.as_mut_ptr() as usize - DISTANCES;
        for factors in [[1.0f32; 4], [1.0; 4], [2.0, 0.75, 0.5, 1.0], [1.0, 1.0, 1.0, 0.0]] {
            data[AT..AT + 4].copy_from_slice(&factors.map(f32::to_bits));
            let mut expected = data;
            if factors[3] > 0.0 {
                expected[AT..AT + 4].copy_from_slice(&factors.map(|f| (f * 1.5).to_bits()));
            }
            // SAFETY: only the two initialized rows in data are accessed.
            unsafe { loaded(base, 1.5) };
            assert_eq!(data, expected);
        }
    }

    #[test]
    fn off_and_unrecognized_code_do_not_install_a_hook() {
        let mut code = [0x90u8; 32];
        let base = code.as_mut_ptr() as usize - LOAD.rva;
        code[..LOAD.entry.len()].copy_from_slice(LOAD.entry);
        let before = code;
        // SAFETY: the loader can only inspect this stand-in entry.
        unsafe { install(base, 1.0) };
        assert_eq!(code, before);
        code[0] ^= 1;
        let before = code;
        // SAFETY: the first instruction differs, so the detour must be refused.
        unsafe { install(base, 1.5) };
        assert_eq!(code, before);
    }
}
