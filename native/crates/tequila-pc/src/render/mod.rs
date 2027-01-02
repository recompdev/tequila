//! The renderer: what draws the game's frame (`docs/PC_RENDER.md`).
//!
//! The engine's own graphics functions are replaced as a whole: what they would have written as console commands is read from the
//! engine's state and recorded into D3D12 command lists of ours. No console command, table or descriptor is made or read on the way.
//!
//! * [`desc`]: a pipeline as the engine describes it (programs by hash, fixed-function state).
//! * [`plan`]: what a pipeline of ours wants set before a draw or dispatch, in root parameter order.
//! * [`pack`]: the finished PC programs and their binding data ([`bindings`]). [`rootsig`]: a pipeline's root signature and its plan, made
//!   of that data. [`pipelines`]: all of it for a description, and the pipeline state from a thread of its own ([`values`] and [`joined`]: which
//!   programs fit each other; [`formats`]: the engine's formats as the card has them). [`programs`]: the engine's pipeline objects.
//! * [`card`]: which card, and its device. [`space`]: the title's memory on the card, [`buffers`]: what the engine puts into it. [`textures`], [`targets`], [`views`]: what is
//!   drawn into and read from; [`alias`]: which of it nothing is left of, and what can share memory. [`files`]: the textures of the game's files. [`rays`]: the structures rays are traced through.
//! * [`amd_ags`]: the device by way of AMD's own library, where there is one.
//! * [`device`]: what the engine takes for the console's device; [`objects`], [`resources`], [`samplers`]: what that gives it; [`sizes`], [`pace`],
//!   [`met`]: what it answers and hears.
//! * [`engine`]: what is read of the engine's state. [`recorder`]: draws, dispatches, clears, copies and queries, made of it; [`layouts`]: the
//!   barriers between them. [`submit`]: the lists on the card's queues. [`present`]: the end of a frame. [`screen`]: the window.
//! * [`neural`]: NVIDIA's neural rendering on the finished picture, under the interface.
//! * [`dlss`]: NVIDIA's upscaler in the place of the engine's. [`generate`], [`dlssg`]: pictures between the engine's frames. [`streamline`]: NVIDIA's
//!   library that makes and shows them by itself, with Reflex.
//! * [`hooks`]: the engine's functions that all this takes the place of, [`asked`]: what its processor can read of what the card wrote, [`on256`]: numbers changed in others; [`start`]: how it gets there. [`sheet`]: what is in our textures,
//!   [`listing`]: what was drawn, [`figures`]: what the player's panel shows of it, [`crash`]: what the card was at when it stopped, [`driver`]: what the driver does about pipelines,
//!   [`broken`]: those its compiler crashes on.
mod ab;
mod anr;
mod anrfg;
mod anr_light;
mod ahead;
mod alias;
mod amd_ags;
mod asked;
pub mod bindings;
mod broken;
mod budget_news;
pub(crate) mod buffers;
pub(crate) mod busy;
mod cables;
mod cached;
pub(crate) mod canvas;
mod capture;
mod card;
mod cardawake;
pub(crate) mod clock;
pub(crate) mod compared;
pub(crate) mod compiled;
mod cpubound;
mod crash;
pub(crate) mod cvv;
mod driver;
mod driver_cache_eh;
mod driver_profile;
pub(crate) mod startup_profiles;
pub(crate) mod created;
pub mod desc;
mod detile_eh;
mod desc_eh;
pub(crate) mod dlss;
mod dlss_inputs;
mod dlss_resets;
pub(crate) mod neural;
mod neural_direct;
mod dlssg;
mod eh_repairs;
pub(crate) mod flush;
mod guard;
mod nvidia_files;
mod device;
pub mod formats;
pub mod joined;
pub mod pack;
pub mod pipelines;
pub mod plan;
pub mod pt;
pub(crate) mod pool;
pub mod rootsig;
pub(crate) mod rr;
mod rr_hit;
pub mod values;
pub(crate) mod decode;
mod ends;
pub(crate) mod engine;
pub(crate) mod facts;
mod fast;
pub(crate) mod fast_codec;
#[cfg(test)]
mod fast_codec_bench;
mod fast_unpack;
#[cfg(test)]
mod fast_unpack_tests;
mod field;
pub(crate) mod figures;
mod filling;
mod finished;
mod gbuffer_fast;
mod gdeflate_bridge;
mod gdeflate_store;
pub(crate) mod gdeflate_loader;
pub mod gdeflate_encode;
pub mod gdeflate_prebuild;
pub mod generate;
mod given_back;
pub(crate) mod files;
mod files_card;
mod files_tiles;
pub mod frames;
pub(crate) mod fsr;
mod fsrfg;
mod gaps;
#[path = "handles.rs"]
mod handle_api;
// Keep the file identity at the two ends of a streamed handle's lifetime.
pub(crate) mod handles {
    pub(crate) use super::handle_api::*;
    // (They go through [`super::views::fade`], and may have another source than the game's files.)
    pub(crate) use super::gdeflate_loader::{hand_out, release, set_levels, wants_reads};
}
pub(crate) mod hdr;
mod hdr_hooks;
mod hitch_chain;
mod hooks;
pub use hooks::{handset_geometry, handset_texture, refresh_geometry};
pub(crate) mod kept;
pub(crate) mod labels;
pub(crate) mod laid;
mod kin;
pub(crate) mod light;
mod layouts;
pub(crate) mod ledger;
mod list_bias;
pub(crate) mod libraries;
pub(crate) mod limit;
mod lz4;
mod long_noise;
pub(crate) mod mapper;
#[path = "mod_reaper.rs"]
mod reaper;
mod meshtrim;
mod met;
mod no_drop_once;
mod objects;
mod overlap;
mod on256;
pub(crate) mod idle;
mod input_wait;
mod pace;
mod parts;
mod passes;
pub mod pictures;
mod present;
mod listing;
pub(crate) mod lives;
#[path = "../journal/taps/lists.rs"]
pub(crate) mod lists;
mod looks;
pub(crate) mod map_resolution;
mod screen;
mod shading_rate;
pub(crate) mod sharpen;
mod sheet;
mod shelf;
mod placed_rt;
pub(crate) mod places;
mod preload;
mod prepare;
mod prepare_dedup;
pub(crate) mod pressure;
pub(crate) mod refresh;
pub(crate) mod programs;
mod proton_eh;
pub(crate) mod raw;
mod raw_seen;
mod raw_shadows;
mod raw_title;
pub(crate) mod rays;
mod rays_warm;
pub(crate) mod read_back;
pub(crate) mod recorder;
mod rectangles;
mod rings;
pub(crate) mod antilag;
pub(crate) mod reflex;
pub(crate) mod records;
mod renewed;
mod residency_priority;
pub(crate) mod resources;
mod sampler_places;
pub(crate) mod samplers;
mod scenes;
mod sizes;
pub(crate) mod slow;
pub(crate) mod smooth;
pub(crate) mod space;
mod sides;
mod start;
mod stock;
pub(crate) mod strayed;
#[path = "streamline.rs"]
mod streamline_impl;
pub(crate) mod streamline {
    pub(crate) use super::streamline_impl::*;

    /// The player ends the game: what makers' libraries hold of the card is let go of.
    pub(crate) fn ended_in_good_order() {
        super::streamline_impl::ended_in_good_order();
        super::amd_ags::end();
    }
}
pub(crate) mod submit;
pub(crate) mod targets;
mod tex_fast_eh;
pub(crate) mod tex_frame_budget;
#[path = "textures.rs"]
mod textures_impl;
pub(crate) mod textures {
    pub(crate) use super::textures_impl::*;
    // Only files_card imports the size cache. Targets keep their own implementation.
    pub(super) use super::tex_fast_eh::AllocationSizes;
}
mod theirs;
mod mip_bias;
pub mod upscaler;
mod tickhold;
mod xefg;
mod xess;
mod tokens;
mod trail;
mod trial;
mod true_native;
mod turns;
pub(crate) mod unlock;
pub(crate) mod views;
pub(crate) mod vipt;
mod vblanks;
mod vram_tune_eh;
mod waits;
pub(crate) mod warp;
pub(crate) mod work;
#[cfg(test)]
pub(crate) mod testgpu;
#[cfg(test)]
mod barriers_cost;
#[cfg(test)]
mod indirect_cost;
#[cfg(test)]
mod space_cost;

pub(crate) use files::Landing;
pub use prepare::{compile_everything, only_compiles};
pub use start::Places;

/// Makes the device this renderer draws with. An error says what the PC's cards lack. Call once, before anything else asks for a device.
pub fn card() -> Result<(), String> {
    let made = card::make().map_err(|e| format!("PC renderer: {e}"));
    driver_cache_eh::settled();
    made
}

/// Opens the optional DirectStorage Fast-Stream Cache store & background encoder after all mods are known.
pub(crate) fn start_gdeflate_cache(cache_root: &std::path::Path) {
    gdeflate_bridge::start(cache_root);
}

/// The textures whose [`handles::Content`] has this path hash are those of this file (the engine's object of it).
pub(crate) fn note_texture_pool(path: u32, file: usize) {
    if gdeflate_loader::on() {
        gdeflate_bridge::note_pool(path, file);
    }
}

/// Stops background GDeflate encoding and flushes the Fast-Stream Cache store cleanly before process exit.
pub(crate) fn flush_gdeflate_cache() {
    gdeflate_bridge::flush();
}

/// Replaces the engine's graphics functions ([`start::install`]), and then how it fills the tables its passes share ([`desc_eh`]).
///
/// # Safety
/// As [`start::install`].
pub unsafe fn install(base: usize, places: &Places) -> Result<(), String> {
    // SAFETY: the caller's.
    unsafe {
        start::install(base, places)?;
        desc_eh::install(base);
    }
    Ok(())
}

/// The player's card: so many-th of [`cards`], from 1 (none: Windows' choice). Before [`card`].
pub(crate) fn choose_card(which: Option<usize>) {
    card::choose(which);
}

pub(crate) use canvas::meant_for;
pub(crate) use prepare::{ANEW, begins_again, set_threads as set_compile_threads};

/// How far the engine's bars above and below its scenes are in is known from here on.
///
/// # Safety
/// The program of this build is mapped at `base`, for good.
pub unsafe fn watch_scene_bars(base: usize) {
    // SAFETY: the caller's.
    unsafe { canvas::install(base) }
}

/// Whether the end of a frame runs beside the next one with the settings as they are now ([`overlap`]).
pub(crate) fn ends_beside() -> bool {
    overlap::wanted()
}

/// The same before the game runs, when nobody knows yet whether Ray Reconstruction is to be had.
pub(crate) fn will_end_beside() -> bool {
    overlap::would_be()
}

/// Whether the last frame's end ran beside this one ([`overlap`]): what the engine's side decides by, where a frame is handed over.
pub(crate) fn overlap_live() -> bool {
    overlap::live()
}

/// The names of the PC's graphics cards, in the order the setting `adapter` counts them: `#1` is the first.
pub fn cards() -> Vec<String> {
    card::names()
}

/// Wants pictures of everything this renderer draws into, at the end of the next frame: files whose names begin with `path`.
pub fn contact_sheet(path: &std::path::Path) {
    sheet::ask(path);
}

/// The game ends: what the run missed of Windows' shader cache goes to disk.
pub(crate) fn write_missed_pipelines() {
    finished::ends();
}

/// The run ends with a crash at `place` (a library and a place in it).
pub(crate) fn crashed(place: &str) {
    neural::crashed(place);
}

/// How many of the engine's pipelines are asked for and not made yet.
pub fn pipelines_waiting() -> u64 {
    hooks::pipelines_waiting()
}

/// Whether pipelines nobody wants any more stay ([`pipelines::all_stay`]).
pub(crate) fn pipelines_stay(on: bool) {
    pipelines::all_stay(on);
}

/// Whether pipelines are being made, or the driver's own threads work on some.
pub(crate) fn compiles() -> bool {
    /// Milliseconds in a second that are nothing (`driver::quiet` has the same measure).
    const NOTHING: f64 = 20.0;
    pipelines_waiting() > 0 || driver::lately() > NOTHING
}

/// How many bytes of the card's memory are in pictures that the engine gave up and that are not gone yet.
pub(crate) fn pictures_given_up() -> u64 {
    hooks::pictures_given_up()
}

/// Whether somebody goes by the pages the engine lays its render targets over ([`alias`]).
pub(crate) fn wants_pool_pages() -> bool {
    textures::wants_pages()
}

/// The frame of the textures' books ([`alias::now`]).
pub(crate) fn frame_now() -> u32 {
    alias::now()
}

/// How many bytes of memory the card has (0: there is no card yet).
pub(crate) fn card_memory() -> u64 {
    card::get().map_or(0, |card| card.memory)
}

/// Whether rays find anything in this run: what the player chose and the card can do, settled when it is asked first.
pub(crate) fn finds_with_rays() -> bool {
    light::rays()
}

pub(crate) fn is_nvidia() -> bool {
    card::get().is_some_and(|card| card.vendor == driver_profile::NVIDIA)
}

/// By what the card says of itself (`false` while none is chosen, and for one that another library passes off as NVIDIA's).
pub(crate) fn is_radeon() -> bool {
    card::radeon().is_some()
}

/// The card runs programs that trace rays (`true` while none is chosen).
pub(crate) fn card_traces() -> bool {
    card::traces()
}

/// The graphics cards of this PC by name, the fastest first.
pub(crate) fn card_names() -> Vec<String> {
    card::names()
}

/// What the game has of the card's memory, and what it may have.
pub(crate) fn card_memory_used() -> Option<[u64; 2]> {
    card::memory_used()
}

/// Whether the card's memory is short, or some of it was refused lately.
pub(crate) fn card_memory_short() -> bool {
    card::short()
}

pub(crate) fn card_memory_pressure() -> (bool, bool) {
    match limit::pressure() { limit::Pressure::Normal => (false, false), limit::Pressure::Small => (true, false), limit::Pressure::Tight => (false, true) }
}

/// Free local VRAM bytes from the last frame-end sample (`None` when unknown or refused).
pub(crate) fn card_memory_headroom() -> Option<u64> {
    let [used, room] = card::seen();
    (room != 0).then(|| room.saturating_sub(used))
}

/// The card's name.
pub(crate) fn card_name() -> Option<String> {
    figures::card_name()
}

/// NVIDIA's driver keeps so many MiB for this program's programs, from the next start on.
pub(crate) fn keep_room(mib: u32) -> Result<(), String> {
    driver_profile::keep_room(mib)
}

/// How busy the card is, in percent, by the time of our own lists ([`work`]): nothing in the first second somebody asks. (NVIDIA's driver is asked only
/// where there is no such clock, or somebody wants that.)
pub(crate) fn card_busy() -> Option<f32> {
    let own = work::share();
    if work::by_driver() || work::has_none() { work::busier(driver_profile::busy(), own) } else { own }
}

/// Whether [`card_busy`] is to be asked although nobody sees the answer: as it was before, to compare.
pub(crate) fn card_busy_always() -> bool {
    work::by_driver()
}

/// Where so many bytes of the game's files go that somebody wants at this address.
pub(crate) fn landing(at: usize, bytes: usize) -> Landing {
    handles::files().map_or(Landing::There, |files| files.landing(at, bytes))
}

/// They are there, or (`ok`) will not come.
pub(crate) fn landed(landing: Landing, bytes: usize, ok: bool) {
    if let (Landing::Texture(buffer, from), Some(files)) = (landing, handles::files()) {
        files.bytes_landed(&buffer, from, bytes, ok);
    }
}

/// Streamed memory goes back to its pool, and others get it: nothing of it may be seen any more.
pub(crate) fn memory_goes(address: usize, bytes: usize) {
    hooks::streamed_out(address, bytes);
}
