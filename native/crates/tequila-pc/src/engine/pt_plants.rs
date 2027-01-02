//! Adapted from larp-more-better v0.9.0 native/rt_scene.rs (GPL-3.0-or-later).
//!
//! Hooks the title's main RT scene fill (`INSERT_CALL` -> `INSERT`) so that while path traced sun
//! shadows are active (`LARP_PT_PLANT_SHADOWS`, default on), the inserted BVH settings disable
//! plant cell culling (`PLANT_CELL = 0.0`) and enable plant wind BLAS updates out to 48 m
//! (`PLANT_WIND_ON = 1`, `PLANT_WIND_REACH = 48.0`). Restores the title's requested BVH settings
//! when path traced sun shadows turn off.

use std::sync::atomic::{
    AtomicBool, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

use super::image;
use crate::render::pt::plants;

const MAIN_SCENE: usize = 0x0852_7dc8;
const REQUESTED_BVH_SETTINGS: usize = 0x140;
const INSERTED_BVH_SETTINGS: usize = 0x2b0;

const INSERT_CALL: usize = 0x016e_fab6;
const INSERT: usize = 0x0326_1fd0;
const CALL: [u8; 5] = [0xe8, 0x15, 0x25, 0xb7, 0x01];
const INSERT_ENTRY: [u8; 16] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0xf8,
];

const PLANT_WIND_ON: usize = 0x44;
const PLANT_WIND_REACH: usize = 0x48;
const PLANT_CELL: usize = 0x4c;
const PLANT_WIND_METRES: f32 = 48.0;

const DYNAMIC_STRUCTURES: usize = 0x0840_d8ec;
const LARGE_STRUCTURE_POOL: usize = 0x0842_07d8;
const INSTANCE_CAP: usize = 0x20;
const INSTANCES: usize = 0x24;

const GUARDS: &[(usize, &[u8])] = &[(INSERT_CALL, &CALL), (INSERT, &INSERT_ENTRY)];

static BASE: AtomicUsize = AtomicUsize::new(0);
static PLANTS_OVERRIDDEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq)]
struct PlantSettings {
    wind: u8,
    reach: f32,
    cell: f32,
}

impl PlantSettings {
    #[cfg_attr(not(test), allow(dead_code))]
    const EVERY_PLANT_SWAYING: Self = Self {
        wind: 1,
        reach: PLANT_WIND_METRES,
        cell: 0.0,
    };

    unsafe fn of(settings: usize) -> Self {
        // SAFETY: caller provides a valid BVH settings block inside the scene object.
        unsafe {
            Self {
                wind: crate::title::get(settings + PLANT_WIND_ON),
                reach: crate::title::get(settings + PLANT_WIND_REACH),
                cell: crate::title::get(settings + PLANT_CELL),
            }
        }
    }

    unsafe fn store(self, settings: usize) {
        // SAFETY: caller provides a valid writable BVH settings block inside the scene object.
        unsafe {
            ((settings + PLANT_WIND_ON) as *mut u8).write(self.wind);
            ((settings + PLANT_WIND_REACH) as *mut f32).write(self.reach);
            ((settings + PLANT_CELL) as *mut f32).write(self.cell);
        }
    }
}

fn plant_wind_metres() -> f32 {
    static REACH: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *REACH.get_or_init(|| {
        std::env::var("LARP_PT_PLANT_WIND_REACH")
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .filter(|&v| v.is_finite() && (8.0..=128.0).contains(&v))
            .unwrap_or(PLANT_WIND_METRES)
    })
}

unsafe fn shape_plants(scene: usize, sun_needs_every_plant: bool) -> PlantSettings {
    // SAFETY: caller holds the live main scene before INSERT reads INSERTED_BVH_SETTINGS.
    unsafe {
        let plants = if sun_needs_every_plant {
            PlantSettings {
                wind: 1,
                reach: plant_wind_metres(),
                cell: 0.0,
            }
        } else {
            PlantSettings::of(scene + REQUESTED_BVH_SETTINGS)
        };
        plants.store(scene + INSERTED_BVH_SETTINGS);
        plants
    }
}

fn dynamic_structure_limit(large_pool: u8) -> u32 {
    if large_pool != 0 { 1024 } else { 384 }
}

unsafe extern "system" fn insert(scene: usize) {
    let base = BASE.load(Acquire);
    // SAFETY: verified retail call site and matching signature.
    unsafe {
        let original: unsafe extern "system" fn(usize) = std::mem::transmute(base + INSERT);
        if scene == 0 || scene != crate::title::get::<usize>(base + MAIN_SCENE) {
            original(scene);
            return;
        }
        let sun = plants::sun_needs_every_plant();
        let applied = if sun {
            PLANTS_OVERRIDDEN.store(true, Relaxed);
            Some(shape_plants(scene, true))
        } else {
            if PLANTS_OVERRIDDEN.load(Relaxed) && PLANTS_OVERRIDDEN.swap(false, Relaxed) {
                shape_plants(scene, false);
                plants::clear_wind_override();
            }
            None
        };
        original(scene);
        if let Some(applied) = applied {
            plants::note_filled_scene(plants::FilledScene {
                wind: applied.wind != 0,
                dynamic_structures: [
                    crate::title::get(base + DYNAMIC_STRUCTURES),
                    dynamic_structure_limit(crate::title::get(base + LARGE_STRUCTURE_POOL)),
                ],
                instances: [
                    crate::title::get(scene + INSTANCES),
                    crate::title::get(scene + INSTANCE_CAP),
                ],
            });
        }
    }
}

/// # Safety
/// The title is mapped at `base`, hash verified, before startup.
pub(super) unsafe fn install(hash: &str, base: usize) {
    if hash != image::BUILD || base == 0 {
        return;
    }
    for &(rva, bytes) in GUARDS {
        if !image::matches(base, rva, bytes) {
            tracing::warn!("RT plants: unexpected bytes at title+{rva:#x}, keeping original scene fill");
            return;
        }
    }
    BASE.store(base, Release);
    // SAFETY: verified original call, matching signature, no running title threads.
    match unsafe { larp_loader::call_site(base + INSERT_CALL, &CALL, insert as *const () as usize) } {
        Ok(()) => tracing::info!(
            "RT plants: hooked scene fill for path traced plant shadows and wind (LARP_PT_PLANT_SHADOWS=0 to disable)"
        ),
        Err(why) => tracing::warn!("RT plants: keeping original scene fill: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_bytes_target_insert() {
        let rel = i32::from_le_bytes(CALL[1..].try_into().unwrap()) as isize;
        assert_eq!((INSERT_CALL + 5).wrapping_add_signed(rel), INSERT);
    }

    #[test]
    fn shape_plants_overrides_and_restores_requested_settings() {
        let mut scene = vec![0u8; 0x340];
        let base = scene.as_mut_ptr() as usize;
        let requested = PlantSettings {
            wind: 0,
            reach: 12.5,
            cell: 2.25,
        };
        // SAFETY: `scene` is large enough for both BVH settings blocks.
        unsafe {
            requested.store(base + REQUESTED_BVH_SETTINGS);
            let applied = shape_plants(base, true);
            assert_eq!(applied, PlantSettings::EVERY_PLANT_SWAYING);
            assert_eq!(PlantSettings::of(base + INSERTED_BVH_SETTINGS), PlantSettings::EVERY_PLANT_SWAYING);
            assert_eq!(PlantSettings::of(base + REQUESTED_BVH_SETTINGS), requested);

            let restored = shape_plants(base, false);
            assert_eq!(restored, requested);
            assert_eq!(PlantSettings::of(base + INSERTED_BVH_SETTINGS), requested);
        }
    }

    #[test]
    fn dynamic_structure_limit_matches_retail_pool_flag() {
        assert_eq!(dynamic_structure_limit(0), 384);
        assert_eq!(dynamic_structure_limit(1), 1024);
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn retail_insert_call_matches_and_hooks() {
        let laid = super::super::program_tests::lay_out();
        let base = laid.base;
        // SAFETY: isolated verified image, no title threads running.
        unsafe {
            larp_loader::taken_for_own_program();
            let guard = (base + INSERT) as *mut u8;
            let byte = guard.read();
            guard.write(0xcc);
            install(image::BUILD, base);
            assert!(image::matches(base, INSERT_CALL, &CALL));
            guard.write(byte);

            install(image::BUILD, base);
            assert!(!image::matches(base, INSERT_CALL, &CALL));
        }
    }
}
