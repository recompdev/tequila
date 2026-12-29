//! What is changed in the engine itself, apart from the functions that reached for the console (those are [`crate::render`]'s, [`crate::system`]'s
//! and the sound's): mistakes of its own that a PC brings out, sizes it has for one screen only, and what the player's settings ask of it.
//!
//! Every change checks the bytes it replaces in the verified retail image. Optional fixes
//! warn and leave the original code in place on mismatch. A failed rollback stops startup.
use std::sync::atomic::AtomicUsize;

use larp_game::hooks::{Function, Hooks};

mod addon_records;
mod audio_cmd_ring;
mod beside;
pub mod budget;
mod buffer_deadline;
mod bvh_pool;
pub mod color_filter;
mod command_pages;
mod crashguard;
pub mod crowds;
mod csm_tuning;
pub mod cutscene_bars;
pub mod draw_distance;
pub mod effects;
mod entity_components;
mod event_pool;
mod exit_game;
mod far_objects;
pub(crate) mod fast_startup;
pub(crate) mod finer;
pub mod first_person;
mod futex;
mod guards;
mod hair;
mod hotspots;
pub mod hud_width;
mod image;
mod interior_bounds;
mod jobpool;
mod joinwake;
mod kind_lookup;
mod model_check;
mod lock_retry;
mod node_lock;
mod node_wait;
pub(crate) mod jobs;
pub(crate) mod object_room;
pub(crate) mod order;
mod page_transitions;
mod patch_pair;
mod phone_exposure;
pub mod placement;
mod poolfull;
#[cfg(test)]
pub(crate) mod program_tests;
pub(crate) mod pt;
pub mod rain;
mod rain_range;
mod ranges;
mod raw_reflections;
mod ray_scene;
mod record32;
mod record_guard;
mod record_room;
mod repairguard;
pub mod shapes;
mod small;
mod spins;
mod split;
mod steady_areas;
mod steady_reflections;
mod tables;
mod textures;
pub mod threads;
mod title_code;
mod tree_fade;
mod tree_keys;
mod tree_quality;
pub(crate) mod ultra;
mod uploads;
mod vehicle_lod_distances;
mod vehfree;
mod vehlock;
pub mod view_angle;
mod view_guard;
mod view_watch;
mod watchdog_table;
mod water_order;
mod weather;
mod weathers;
pub mod wide;

pub use small::leave_out_levels;

/// Optional retail fixes apply by default. Explicit switch values use the same
/// vocabulary and diagnostics as the rest of Native.
fn enabled(name: &str) -> bool {
    std::env::var_os(name).is_none() || larp_core::switch::on(name)
}

/// Where the engine has its functions and data.
pub fn places() -> Result<&'static Hooks, String> {
    larp_game::hooks::hooks(crate::title::BUILD).ok_or_else(|| "the engine: no table for this build of the game".into())
}

/// What a table must have for this build.
fn known<T>(entry: Option<T>, what: &str) -> Result<T, String> {
    entry.ok_or_else(|| format!("the engine: {what} is not in the table for this build"))
}

/// Puts `ours` before a function of the engine's, which can be called through `original` from then on.
///
/// # Safety
/// `f` is of the program mapped at `base`, of which nothing runs yet, and `ours` has the function's signature.
unsafe fn before(base: usize, f: &Function, ours: usize, original: &AtomicUsize, what: &str) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    unsafe { larp_loader::detour(base + f.rva, f.entry, f.rip_relative, ours, original) }.map_err(|e| format!("the engine: {what} at +{:#x}: {e}", f.rva))
}

/// Changes some bytes of the engine's code.
///
/// # Safety
/// `rva` is in the program mapped at `base`, and nobody runs that code now.
unsafe fn change(base: usize, rva: usize, old: &[u8], new: &[u8], what: &str) -> Result<(), String> {
    // SAFETY: by contract; the bytes are compared.
    unsafe { larp_loader::patch(base + rva, old, new) }.map_err(|e| format!("the engine: {what} at +{rva:#x}: {e}"))
}

/// The calling thread's block of the program's thread-local data (nought: it has none).
pub(crate) fn thread_block() -> usize {
    let array: usize;
    // SAFETY: the thread's own pointer to its array of blocks.
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    match larp_loader::title_tls_index() {
        // SAFETY: the array has a place for every module with such data.
        Some(slot) if array != 0 => unsafe { ((array + slot as usize * 8) as *const usize).read() },
        _ => 0,
    }
}

/// What has to come last of all, because others compare the places it changes: right before the program runs.
///
/// # Safety
/// As [`install`], and nothing else is put in after it.
pub unsafe fn finish(base: usize, info: &larp_pe::ImageInfo) {
    // Join wake and jobs have checked the original scheduler. The scan's hash
    // includes QueuePop at +0x70, which the spin fix replaces next.
    hotspots::install_priority_scan(base, info);
    spins::install(base);
    hotspots::install(base, info);
    // (The thread this runs on is the one the program begins on.)
    placement::first();
}

/// Puts all of them in place.
///
/// # Safety
/// The program of this build ([`crate::title::BUILD`]) is mapped at `base` and nothing of it runs yet; the settings are loaded.
pub unsafe fn install(base: usize) -> Result<(), String> {
    let hooks = places()?;
    // SAFETY: by contract.
    unsafe {
        threads::activate(base)?;
        audio_cmd_ring::start(crate::title::BUILD, base)?;
        buffer_deadline::install(crate::title::BUILD, base)?;
        bvh_pool::install(crate::title::BUILD, base, crate::render::card_memory());
        ray_scene::install(crate::title::BUILD, base);
        far_objects::install(crate::title::BUILD, base);
        steady_reflections::install(crate::title::BUILD, base);
        phone_exposure::install(crate::title::BUILD, base)?;
        ranges::install(base, hooks)?;
        tables::install(base, hooks)?;
        textures::install(base)?;
        small::install(base, hooks)?;
        // (It compares the places the next one changes.)
        joinwake::install(crate::title::BUILD, base);
        jobs::install(base)?;
        object_room::install(base)?;
        draw_distance::install(base, hooks)?;
        view_watch::install(base);
        order::install(base, hooks)?;
        effects::install(base)?;
        finer::install(base)?;
        first_person::install(base, hooks)?;
        view_angle::install(base)?;
        crowds::install(base, hooks)?;
        steady_areas::install(crate::title::BUILD, base);
        color_filter::install(crate::title::BUILD, base);
        rain_range::install(base, hooks)?;
    }
    cutscene_bars::install(base);
    // SAFETY: by contract.
    unsafe { exit_game::install(base) };
    csm_tuning::install(crate::title::BUILD, base);
    ultra::install(base);
    // SAFETY: by contract.
    unsafe { ultra::full_reflections(base) };
    hair::install(base, image::BYTES);
    // SAFETY: by contract.
    unsafe { tree_quality::install(crate::title::BUILD, base) }?;
    // SAFETY: by contract.
    unsafe { tree_fade::install(crate::title::BUILD, base) };
    // (Two ends of the game Darner's players met, kept from happening.)
    record_guard::install(crate::title::BUILD, base);
    record_room::install(crate::title::BUILD, base);
    // (And those Tequila's met: pools that run empty, lists that run in a circle, an object that is gone, a repair asked for without end.)
    guards::install(base);
    // SAFETY: by contract.
    unsafe {
        record32::install(base)?;
        crashguard::install(crate::title::BUILD, base);
        repairguard::install(crate::title::BUILD, base);
    }
    jobpool::install(crate::title::BUILD, base);
    poolfull::install(crate::title::BUILD, base);
    vehfree::install(crate::title::BUILD, base, image::BYTES);
    vehlock::install();
    node_lock::install(crate::title::BUILD, base);
    node_wait::install(crate::title::BUILD, base);
    lock_retry::install(crate::title::BUILD, base);
    watchdog_table::install(crate::title::BUILD, base);
    // SAFETY: by contract.
    unsafe { view_guard::install(crate::title::BUILD, base) };
    // (Foam and ripples of small waters, on unless `LARP_WATER_DISTURBER_ORDER=0`. It compares the lock `spins` replaces in `finish`.)
    // SAFETY: by contract.
    unsafe { water_order::install(crate::title::BUILD, base) };
    // (More of the kind, from Suspect Native and Darner: each compares its places first, and is left out where one of them differs.)
    event_pool::install(base);
    vehicle_lod_distances::install(base);
    interior_bounds::install(base);
    entity_components::install(base);
    page_transitions::install(base);
    model_check::install(base);
    kind_lookup::install(base);
    addon_records::install(base);
    uploads::install(base);
    Ok(())
}

// Check registered images after classic clients have loaded. A file on disk,
// a disabled library entry or a failed LoadLibrary is not a weather provider.
fn external_weather(mods_off: bool) -> bool {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    // SAFETY: static, terminated basename. We neither own nor dereference the handle.
    !mods_off && !unsafe { GetModuleHandleW(windows_sys::w!("DynamicWeatherSeasons.asi")) }.is_null()
}

/// Decide once before game entry. The standalone rain path also hooks the
/// dynamic weather update when the normal weather fix is off.
///
/// # Safety
/// Same preconditions as install.
pub(super) unsafe fn install_weather(base: usize) -> Result<(), String> {
    if external_weather(larp_modman::env_off()) {
        tracing::info!("weather: DynamicWeatherSeasons.asi loaded, leaving schedule and rain updates to the plugin");
        return Ok(());
    }
    // SAFETY: by contract.
    unsafe { weathers::install(base)? };
    // (On unless `LARP_WEATHER_FIX=0`, `LARP_RAIN_FIX=0`.)
    weather::install(base);
    rain::install(base, image::BYTES, weather::installed());
    Ok(())
}

#[cfg(test)]
mod weather_owner_tests {
    use super::external_weather;

    #[test]
    fn native_when_no_provider_is_loaded() {
        assert!(!external_weather(true));
        assert!(!external_weather(false));
    }

    #[test]
    #[ignore = "set TQ_TEST_WEATHER_MODULE to DynamicWeatherSeasons.asi and run with --test-threads=1"]
    fn only_a_loaded_provider_with_mods_enabled_takes_weather() {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::FreeLibrary;
        use windows_sys::Win32::System::LibraryLoader::{DONT_RESOLVE_DLL_REFERENCES, LoadLibraryExW};

        let path = std::env::var_os("TQ_TEST_WEATHER_MODULE").expect("weather test image");
        let wide: Vec<u16> = path.encode_wide().chain([0]).collect();
        assert!(!external_weather(false));
        // SAFETY: map the test image without running its code or resolving dependencies.
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), DONT_RESOLVE_DLL_REFERENCES) };
        assert!(!module.is_null());
        let enabled = external_weather(false);
        let disabled = external_weather(true);
        // SAFETY: release exactly the reference obtained above.
        unsafe { FreeLibrary(module) };
        assert!(enabled);
        assert!(!disabled);
        assert!(!external_weather(false));
    }
}
