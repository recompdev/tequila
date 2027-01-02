//! What is changed in the engine itself, apart from the functions that reached for the console (those are [`crate::render`]'s, [`crate::system`]'s
//! and the sound's): mistakes of its own that a PC brings out, sizes it has for one screen only, and what the player's settings ask of it.
//!
//! Every change checks the bytes it replaces in the verified retail image. Optional fixes
//! warn and leave the original code in place on mismatch. A failed rollback stops startup.
use std::sync::atomic::AtomicUsize;

use larp_game::hooks::{Function, Hooks};

mod addon_records;
mod aim_selection;
mod anim_walk;
mod at_speed;
mod audio_cmd_ring;
mod beside;
pub(crate) mod bones;
mod broken_halves;
pub mod budget;
mod buffer_deadline;
mod buffer_eh;
mod bvh_pool;
pub mod color_filter;
mod command_pages;
mod countdown_carry;
mod crashguard;
mod crit_path_opt;
mod drawn_steps;
mod vehicleguard;
mod junctionguard;
pub mod crowds;
pub(crate) mod csm_tuning;
pub mod cutscene_bars;
pub(crate) mod cutscene_question;
mod depth_copy;
pub mod draw_distance;
mod early;
pub mod effects;
mod entity_components;
mod event_pool;
pub(crate) mod exit_game;
pub(crate) use exit_game::{answers as game_exit_answers, show_game_row as show_game_exit_row};

/// Installs the built-in Exit Game hook after late plugins have had a chance to load.
///
/// # Safety
/// The title image is mapped and nothing of it has run yet.
pub(crate) unsafe fn install_exit_game(base: usize) {
    // Profiles, accepted archive overlays and late storage plugins are now known.
    gdeflate_mod_guard::start();
    // SAFETY: by contract.
    unsafe { exit_game::install(base) };
}
mod fade_in;
mod far_objects;
pub(crate) mod fast_startup;
pub(crate) mod finer;
pub mod first_person;
mod first_speed;
mod futex;
#[path = "../render/gdeflate_mod_guard.rs"]
pub mod gdeflate_mod_guard;
pub(crate) mod gradient;
pub(crate) mod guards;
mod hair;
mod hair_rays;
mod hand_over;
mod highfps_fixes;
mod hotspots;
mod tick_world;
pub mod hud_width;
mod image;
mod indirect_mesh;
mod interior_bounds;
mod job_wake;
mod jobpool;
pub(crate) mod joinwake;
mod kind_lookup;
mod lamp_sort;
mod light_halves;
mod loads;
mod model_check;
mod model_detail;
mod lock_retry;
mod long_session_pools;
mod many_doors;
mod map_instances_eh;
mod masked_stores;
mod missing_part;
mod model_waits;
mod near_detail;
mod node_lock;
mod node_wait;
pub(crate) mod jobs;
pub(crate) mod job_room;
mod tick_cscene_b;
pub(crate) mod object_room;
pub(crate) mod order;
mod packed_bvh;
mod page_transitions;
mod patch_pair;
mod people;
mod phone_exposure;
mod photo_mode;
pub(crate) mod pipeline_eh;
pub mod placement;
mod poolfull;
#[cfg(test)]
pub(crate) mod program_tests;
pub(crate) mod pt;
mod pt_plants;
pub mod rain;
mod rain_range;
mod ranges;
mod raw_reflections;
mod ray_scene;
mod record32;
mod record_guard;
mod record_room;
mod release_lists;
mod repairguard;
mod requests;
mod reset_pass;
mod rt_gather;
pub(crate) use rt_gather::{ask_high_detail, high_detail_radius};
mod script_end;
mod script_fixes;
mod script_rate;
mod script_time;
pub mod shapes;
mod shared_pages;
mod shared_shader;
mod slots;
mod small;
mod sound_flags;
mod spins;
mod split;
mod stability_fixes;
mod stale_job;
mod steady_areas;
mod steady_reflections;
mod streamed_geom_eh;
mod sun_every_pixel;
mod tables;
pub(crate) mod texture_distance;
mod temporal_mask;
mod textures;
mod tick_96f50;
pub mod threads;
mod title_cap_eh;
mod tick_4da0;
mod tick_4dcd;
mod tick_63cd0;
mod title_code;
mod tree_change;
mod title_perf_eh;
mod street_lamps;
#[cfg(test)]
mod real;
mod tree_fade;
mod tick_2628;
mod tree_keys;
mod tree_quality;
mod tree_reflections;
pub(crate) mod ultra;
mod update_profile;
mod uploads;
mod update_spin;
mod vehicle_lod_distances;
mod vehcontacts;
mod vehfree;
mod vehlock;
pub mod view_angle;
pub(crate) mod view_log;
mod view_guard;
mod view_watch;
mod visible;
mod watchdog_table;
mod water_glass;
mod water_order;
mod water_step;
pub(crate) mod weather;
mod weathers;
mod wheelguard;
mod wide_clear;
pub mod wide;
pub mod wide_interface;
mod world_clear;

pub use small::leave_out_levels;

/// Optional retail fixes apply by default. Explicit switch values use the same
/// vocabulary and diagnostics as the rest of Native.
fn enabled(name: &str) -> bool {
    enabled_with(name, std::env::var_os(name).as_deref())
}

/// The same for a value already read.
fn enabled_with(name: &str, value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none() || larp_core::switch::value_on(name, value)
}

/// A fix that does not find the code it was written for is left out, and the log says so.
fn or_without(placed: Result<(), String>) {
    if let Err(why) = placed {
        tracing::warn!("{why}; left out");
    }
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
pub(crate) unsafe fn before(base: usize, f: &Function, ours: usize, original: &AtomicUsize, what: &str) -> Result<(), String> {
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

/// The same for a mistake of the engine's that the game can be played with: `switch` set to 0 leaves it, and where the bytes are others (a mod was there
/// before us, perhaps) they stay, with a word in the log.
///
/// # Safety
/// As [`change`].
unsafe fn mend(base: usize, switch: &str, rva: usize, old: &[u8], new: &[u8], what: &str) {
    if !enabled(switch) {
        tracing::info!("the engine: {what}: left as it is ({switch})");
        return;
    }
    // SAFETY: by contract.
    if let Err(why) = unsafe { change(base, rva, old, new, what) } {
        tracing::warn!("{why}; it stays as it is");
    }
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
    // (Behind `order`, which says whether `split` has the lighting, and behind path tracing, which compares some of the job's calls and takes others.)
    // SAFETY: by contract.
    unsafe { light_halves::install(base) };
    // (It compares all of the walk's code, in which the hint of `hotspots` goes, and is called by `pt_plants`, which compares its head.)
    rt_gather::install(base);
    // Join wake and jobs have checked the original scheduler. The scan's hash
    // includes QueuePop at +0x70, which the spin fix replaces next.
    hotspots::install_priority_scan(base, info);
    spins::install(base);
    hotspots::install(base, info);
    // (The thread this runs on is the one the program begins on.)
    placement::first();
    // (Only with `LARP_UPDATE_PROFILE`. It changes nothing of the program's.)
    // SAFETY: by contract.
    unsafe { update_profile::start(base, info.size_of_image as usize) };
}

/// Puts all of them in place.
///
/// # Safety
/// The program of this build ([`crate::title::BUILD`]) is mapped at `base` and nothing of it runs yet; the settings are loaded.
pub unsafe fn install(base: usize) -> Result<(), String> {
    let hooks = places()?;
    let distance_start;
    // SAFETY: by contract.
    unsafe {
        threads::activate(base)?;
        tick_cscene_b::install(base)?;
        audio_cmd_ring::start(crate::title::BUILD, base)?;
        sound_flags::install(base);
        buffer_deadline::install(crate::title::BUILD, base)?;
        early::install(crate::title::BUILD, base)?;
        visible::install(crate::title::BUILD, base)?;
        shared_pages::install(crate::title::BUILD, base);
        bvh_pool::install(crate::title::BUILD, base, crate::render::card_memory());
        packed_bvh::install(crate::title::BUILD, base);
        pt_plants::install(crate::title::BUILD, base);
        ray_scene::install(crate::title::BUILD, base);
        indirect_mesh::install(base);
        far_objects::install(crate::title::BUILD, base);
        larp_rays::install(base);
        tick_96f50::install(crate::title::BUILD, base);
        steady_reflections::install(crate::title::BUILD, base);
        photo_mode::install(crate::title::BUILD, base);
        streamed_geom_eh::install(crate::title::BUILD, base)?;
        drawn_steps::install(base);
        phone_exposure::install(crate::title::BUILD, base)?;
        pipeline_eh::install(crate::title::BUILD, base)?;
        ranges::install(base, hooks)?;
        tables::install(base, hooks)?;
        tick_2628::install(crate::title::BUILD, base)?;
        textures::install(base)?;
        // (On unless `LARP_MODEL_WAITS=0`.)
        model_waits::install(base);
        buffer_eh::install(base);
        depth_copy::install(crate::title::BUILD, base)?;
        small::install(base, hooks)?;
        tick_63cd0::install(base);
        // (It compares the places the next one changes.)
        joinwake::install(crate::title::BUILD, base);
        let look_before_wait = job_wake::requested(base);
        jobs::install(base)?;
        // (An optional fix: where something else changed this place first, the code is left as it is.)
        if let Err(error) = requests::install(base) {
            tracing::warn!(%error, "the engine: skipping the emptied-request guard");
        }
        if look_before_wait {
            job_wake::install(base);
        }
        object_room::install(base)?;
        job_room::install(base)?;
        distance_start = draw_distance::install(base, hooks)?;
        view_watch::install(base);
        // Check the ordered loop before order::install redirects its wait for deferred wakes.
        hand_over::install(base);
        order::install(base, hooks)?;
        crit_path_opt::install(base, hooks);
        effects::install(base)?;
        finer::install(base)?;
        texture_distance::install(base)?;
        // (From EngineHook: mistakes in the game's scripts, on unless `LARP_PC_SCRIPT_FIXES=0`.
        // Verify the constructor bytes before any entry-point hook on `+0x3e091c0`, e.g. `script_time`.)
        script_fixes::install(base);
        at_speed::install(base);
        script_time::install(crate::title::BUILD, base)?;
        first_person::install(base, hooks)?;
        view_angle::install(base)?;
        crowds::install(base, hooks)?;
        steady_areas::install(crate::title::BUILD, base);
        tick_world::install(base);
        color_filter::install(crate::title::BUILD, base);
        rain_range::install(base, hooks)?;
        // Before tree_quality, which takes over from it at the four sites both change.
        tree_change::install(crate::title::BUILD, base)?;
    }
    cutscene_bars::install(base);
    // (What a frame without projected decals need not do, on unless `LARP_WIDE_CLEAR=0`.)
    wide_clear::install(base);
    // SAFETY: by contract.
    unsafe { cutscene_question::install(base) };
    csm_tuning::install(crate::title::BUILD, base);
    ultra::install(base);
    // SAFETY: by contract.
    unsafe { ultra::full_reflections(base) };
    hair::install(base, image::BYTES);
    // (Before the renderer's `rays::room`, see there.)
    hair_rays::install(base, image::BYTES);
    // SAFETY: by contract.
    let trees = unsafe { tree_quality::install(crate::title::BUILD, base) }?;
    if tree_quality::gap_closed() {
        crate::settings::trees_mended();
    }
    // SAFETY: the image is still idle. Only a successful tree installation owns all three group slots.
    unsafe { model_detail::install(base, distance_start, trees) }?;
    // SAFETY: by contract.
    unsafe { tree_fade::install(crate::title::BUILD, base) };
    // SAFETY: the same.
    unsafe { tree_reflections::install(crate::title::BUILD, base) };
    // (Two ends of the game Darner's players met, kept from happening.)
    record_guard::install(crate::title::BUILD, base);
    record_room::install(crate::title::BUILD, base);
    // (Off with `LARP_TITLE_CAP_EH=0`: as many records from the layout on, and the lists of map objects' instances kept as they are for their fires.)
    title_cap_eh::install(crate::title::BUILD, base);
    map_instances_eh::install(crate::title::BUILD, base);
    // (And a shader that is still drawn with when it is given back.)
    // SAFETY: by contract.
    unsafe { shared_shader::install(base) };
    // (And those Tequila's met: pools that run empty, lists that run in a circle, an object that is gone, a repair asked for without end.)
    guards::install(base);
    // SAFETY: by contract.
    unsafe {
        record32::install(base)?;
        crashguard::install(crate::title::BUILD, base);
        repairguard::install(crate::title::BUILD, base);
        vehicleguard::install(crate::title::BUILD, base);
        junctionguard::install(crate::title::BUILD, base);
    }
    // SAFETY: the verified title is still stopped.
    unsafe { long_session_pools::install(crate::title::BUILD, base) };
    poolfull::install(crate::title::BUILD, base);
    vehfree::install(crate::title::BUILD, base, image::BYTES);
    vehlock::install();
    // (Two loops of the engine's jobs in fewer cycles, on unless `LARP_TICK_4DCD=0`.)
    tick_4dcd::install(base);
    // SAFETY: by contract.
    unsafe { vehcontacts::install(crate::title::BUILD, base) };
    node_lock::install(crate::title::BUILD, base);
    node_wait::install(crate::title::BUILD, base);
    lock_retry::install(crate::title::BUILD, base);
    watchdog_table::install(crate::title::BUILD, base);
    // (From EngineHook. The search for an instance ends by itself: the guard's search before each one is for `LARP_DRAW_SEARCH=0`.)
    title_perf_eh::slow_frames(base);
    // SAFETY: by contract.
    unsafe {
        if !title_perf_eh::draw_search(base) {
            view_guard::install(crate::title::BUILD, base);
        }
    }
    // SAFETY: the same.
    unsafe { wheelguard::install(crate::title::BUILD, base) };
    // (Foam and ripples of small waters, on unless `LARP_WATER_DISTURBER_ORDER=0`. It compares the lock `spins` replaces in `finish`.)
    // SAFETY: by contract.
    unsafe { water_order::install(crate::title::BUILD, base) };
    // (The waves of shallow water at one speed at any frame rate, on unless `LARP_WATER_STEP=game`.)
    // SAFETY: by contract.
    unsafe { water_step::install(base) };
    // SAFETY: by contract.
    unsafe { countdown_carry::install(base) };
    // (More of the kind, from Suspect Native and Darner: each compares its places first, and is left out where one of them differs.)
    event_pool::install(base);
    vehicle_lod_distances::install(base);
    interior_bounds::install(base);
    entity_components::install(base);
    page_transitions::install(base);
    model_check::install(base);
    // (A walk the update tick waits for, and the order of a frame's lamps, unless `LARP_ANIM_WALK=0` and `LARP_LAMP_SORT=0`.)
    anim_walk::install(base);
    lamp_sort::install(base);
    kind_lookup::install(base);
    tick_4da0::install(base);
    addon_records::install(base);
    uploads::install(base);
    // SAFETY: by contract.
    unsafe {
        aim_selection::install(base, image::BYTES);
        release_lists::install(base);
    }
    // (A loop without an end, a teleport while people are placed, a session that ends: from Mandy and Bedrock.)
    // SAFETY: by contract.
    unsafe {
        many_doors::install(base);
        world_clear::install(base);
        script_end::install(base);
    }
    // (From Mandy, Suspect Native and Bedrock: ends of the game, and what a high frame rate or a change of the settings makes visible.
    // Each compares its places first and has its own switch.)
    reset_pass::install(base);
    missing_part::install(base);
    broken_halves::install(base);
    bones::install(base);
    near_detail::install(base);
    water_glass::install(base);
    script_rate::install(base);
    loads::install(base);
    first_speed::install(base);
    // (The streets' globe lamps light the road from afar as well, on unless `LARP_STREET_LAMPS=0`.)
    let clock = larp_game::hooks::hooks(crate::title::BUILD).and_then(|h| h.weather).map_or(0, |w| base + w.globals.clock);
    // SAFETY: by contract.
    unsafe { street_lamps::install(base, clock) };
    // SAFETY: still idle. Tree quality checks the original selector before gradient wraps it.
    unsafe {
        gradient::install(crate::title::BUILD, base)?;
        fade_in::install(crate::title::BUILD, base)?;
    }
    // (What the title does once a frame by a fixed amount, made to follow the clock, each with a switch `LARP_FIX_*=0` of its own. It goes on from
    // `water_step` and `fade_in`, so both are in before it.)
    // SAFETY: by contract.
    unsafe { highfps_fixes::install(base) };
    // (A job whose object is gone, and the sun's shadows for every second pixel only. `stale_job` looks at the lock that `spins` replaces in
    // `finish`, and leaves it as it is for it. The world's clearing and the scripts' frame rate, which came with these two, are in already.)
    // SAFETY: by contract.
    unsafe {
        or_without(stale_job::install(base));
        or_without(sun_every_pixel::install(base));
    }
    // (From EngineHook: Focus mode where the game's own upscaler draws less than it shows.)
    temporal_mask::install(base);
    // (Only on AMD processors from Zen to Zen 4, and not with `LARP_MASKED_STORES=0`.)
    // SAFETY: by contract.
    unsafe { masked_stores::install(base) };
    // (Each on unless its own `LARP_FIX_*=0`.)
    // SAFETY: by contract.
    unsafe { stability_fixes::install(base) };
    // (Behind all the others, for it only listens: they compare the engine's own code first, and `gradient` changes one of the places it listens at.)
    // SAFETY: by contract.
    unsafe { crate::journal::listens(base) };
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
