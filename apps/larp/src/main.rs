//! `larp`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

mod agility;
mod buffer_deadline;
mod census;
mod copyback;
mod csm_tuning;
mod first_person_fov;
mod hair;
mod heap_events;
mod hooks;
mod inspect;
mod jobpool;
mod long_noise;
mod mips;
mod mods;
mod native;
mod patch_pair;
mod pieces;
mod poolfix;
mod poolfull;
mod rain;
#[cfg(test)]
mod real;
#[cfg_attr(not(test), allow(dead_code))] // Pool constants and refusal counters used by the stub tests.
mod record_room;
mod run;
mod shader;
mod street_lamps;
mod subrender;
mod thread_policy;
mod title_opt;
mod translate;
mod tree_keys;
mod tree_quality;
mod vehfree;
mod vehicles;
mod vehlock;
mod water_step;
mod weather;
mod wide_interface;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};

/// The process's allocator: mimalloc v3 (3.3.2), whose per-thread heaps
/// keep the translation workers and the recording threads from queueing on
/// the system heap's locks. Only Rust's global allocator goes through
/// mimalloc; the title's CRT `malloc`, `XMemVirtualAlloc`, D3D12 and the
/// driver keep the system's heaps and `VirtualAlloc`.
#[cfg(not(feature = "diagnostics"))]
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(feature = "diagnostics")]
#[global_allocator]
static HEAP: larp_gpu::Counting<mimalloc::MiMalloc> = larp_gpu::Counting(mimalloc::MiMalloc);

/// mimalloc tuning:
/// - `mi_option_purge_delay` (`15`): RAM-tiered — keep v3's 1000 ms on hosts
///   with >16 GiB RAM (avoiding re-fault/commit churn) and lower to 10 ms on
///   <=16 GiB hosts when `MIMALLOC_PURGE_DELAY` / `MIMALLOC_RESET_DELAY` are
///   unset.
/// - `mi_option_page_commit_on_demand` (`40`): commit page memory on demand
///   (retained from DarlingLucia / MiniXS tuning).
///
/// Enum ids checked against `libmimalloc-sys` 0.1.49 mimalloc v3
/// `c_src/mimalloc/v3/include/mimalloc.h`; recheck both when bumping it.
const MI_OPTION_PURGE_DELAY: std::ffi::c_int = 15;
const MI_DEFAULT_PURGE_DELAY_MS: std::ffi::c_long = 1000;
const LOW_RAM_PURGE_DELAY_MS: std::ffi::c_long = 10;
const LOW_RAM_MOST_GIB: u64 = 16;
#[cfg(windows)]
const MI_OPTION_PAGE_COMMIT_ON_DEMAND: std::ffi::c_int = 40;

unsafe extern "C" {
    fn mi_option_get(option: std::ffi::c_int) -> std::ffi::c_long;
    fn mi_option_set(option: std::ffi::c_int, value: std::ffi::c_long);
    #[cfg(windows)]
    fn mi_option_set_default(option: std::ffi::c_int, value: std::ffi::c_long);
    fn mi_collect(force: bool);
}

fn explicit_purge_delay() -> Option<String> {
    ["MIMALLOC_PURGE_DELAY", "MIMALLOC_RESET_DELAY"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.trim().is_empty())
}

fn wants_low_ram_purge_delay(explicit: Option<&str>, ram_gib: Option<u64>) -> bool {
    explicit.is_none() && ram_gib.is_some_and(|gib| (1..=LOW_RAM_MOST_GIB).contains(&gib))
}

#[cfg(windows)]
fn total_ram_gib() -> Option<u64> {
    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }
    const _: () = assert!(size_of::<MemoryStatusEx>() == 64);
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }
    let mut status = MemoryStatusEx {
        dw_length: size_of::<MemoryStatusEx>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is initialized with its exact struct size.
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status.ull_total_phys >> 30)
}

#[cfg(not(windows))]
fn total_ram_gib() -> Option<u64> {
    None
}

enum PurgeDelay {
    Lowered { ram_gib: u64 },
    Kept,
    Unexpected { found: std::ffi::c_long },
}

fn tune_mimalloc_purge_delay() -> PurgeDelay {
    #[cfg(windows)]
    // SAFETY: writes mimalloc's default option table for a valid v3 option id.
    unsafe {
        mi_option_set_default(MI_OPTION_PAGE_COMMIT_ON_DEMAND, 1);
    }
    let ram_gib = total_ram_gib();
    if !wants_low_ram_purge_delay(explicit_purge_delay().as_deref(), ram_gib) {
        return PurgeDelay::Kept;
    }
    // SAFETY: reads mimalloc's option table for a valid v3 option id.
    let found = unsafe { mi_option_get(MI_OPTION_PURGE_DELAY) };
    if found != MI_DEFAULT_PURGE_DELAY_MS {
        return PurgeDelay::Unexpected { found };
    }
    // SAFETY: valid v3 option id; explicit env vars were already checked above.
    unsafe { mi_option_set(MI_OPTION_PURGE_DELAY, LOW_RAM_PURGE_DELAY_MS) };
    PurgeDelay::Lowered { ram_gib: ram_gib.unwrap_or_default() }
}

fn report_mimalloc_purge_delay(tuned: &PurgeDelay) {
    match *tuned {
        PurgeDelay::Lowered { ram_gib } => {
            tracing::info!(ram_gib, "mimalloc: purge_delay=10 ms (<=16 GiB host, MIMALLOC_PURGE_DELAY unset)")
        }
        PurgeDelay::Unexpected { found } => tracing::warn!(
            found,
            expected = MI_DEFAULT_PURGE_DELAY_MS,
            "mimalloc: purge_delay option did not read its default; left unchanged"
        ),
        PurgeDelay::Kept => {}
    }
}

type WorkingSetSample = (&'static str, u64);

#[cfg(windows)]
fn private_working_set() -> Option<WorkingSetSample> {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        _page_faults: u32,
        _sizes: [usize; 6],
        pagefile: usize,
        _peak_pagefile: usize,
        _private_usage: usize,
        private_working_set: usize,
        _shared_commit: u64,
    }
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(size_of::<Counters>() == 96);
    const SHORT_FORM: u32 = 72;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(process: *mut std::ffi::c_void, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: size_of::<Counters>() as u32, ..Default::default() };
    // SAFETY: valid current-process pseudo-handle and matching `cb`.
    let filled = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0;
    if filled && c.private_working_set != 0 {
        return Some(("private_ws", c.private_working_set as u64));
    }
    c = Counters { cb: SHORT_FORM, ..Default::default() };
    // SAFETY: valid current-process pseudo-handle and short-form `cb`.
    let filled = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, SHORT_FORM) } != 0;
    filled.then_some(("pagefile", c.pagefile as u64))
}

#[cfg(not(windows))]
fn private_working_set() -> Option<WorkingSetSample> {
    None
}

fn comparable_samples(
    before: Option<WorkingSetSample>,
    after: Option<WorkingSetSample>,
) -> Option<(&'static str, u64, u64)> {
    let ((counter, before), (after_counter, after)) = (before?, after?);
    (counter == after_counter).then_some((counter, before, after))
}

fn post_warmup_mimalloc_collect() {
    let before = private_working_set();
    // SAFETY: mimalloc's forced collection has no preconditions.
    unsafe { mi_collect(true) };
    match comparable_samples(before, private_working_set()) {
        Some((counter, before, after)) => tracing::info!(
            counter,
            ws_before_mb = before >> 20,
            ws_after_mb = after >> 20,
            freed_mb = before.saturating_sub(after) >> 20,
            "mimalloc: post-warmup mi_collect(true)"
        ),
        None => tracing::info!("mimalloc: post-warmup mi_collect(true); working-set samples not comparable"),
    }
}

/// The build's identity (`build.rs` `build_id`), kept in the executable as
/// `TEQUILA-BUILD-ID:<id>;` for release verification and logged at start.
#[used]
static BUILD_ID: &str = concat!("TEQUILA-BUILD-ID:", env!("TEQUILA_BUILD_ID"), ";");

#[derive(Parser)]
#[command(
    name = "tequila",
    version,
    about = "Tequila — High-performance Windows D3D12 compatibility layer (built on VODKA / larp)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check standalone vehicle packages or prepare a loose generation.
    Vehicles {
        /// Package root (defaults to vehicles beside Tequila).
        #[arg(long)]
        directory: Option<PathBuf>,
        /// Loose 1.0.2.1 vehicle base data.
        #[arg(long)]
        stock: Option<PathBuf>,
        /// Compile the validated fleet without starting the game.
        #[arg(long)]
        prepare: bool,
        /// Generation cache to use with --prepare.
        #[arg(long, requires = "prepare")]
        output: Option<PathBuf>,
    },
    /// Replay a private descriptor table trace on the CPU with the title closed.
    #[cfg(feature = "replay")]
    ReplayTables {
        /// Complete .vkt captured with LARP_TABLE_REPLAY_CAPTURE.
        capture: PathBuf,
        /// New directory for the verification report and timing samples.
        #[arg(long)]
        out: PathBuf,
        /// Even number of four-slot control blocks, from 2 through 64.
        #[arg(long, default_value_t = 12)]
        iterations: u32,
        /// Number of worker threads across independent recorded lanes.
        #[arg(long, default_value_t = 1)]
        workers: usize,
    },
    /// Replay one private HDR sharpening capture without starting the title.
    #[cfg(feature = "replay")]
    Replay {
        /// A complete .vkr captured with LARP_REPLAY_CAPTURE.
        capture: PathBuf,
        /// New directory for raw samples, metadata and HLSL.
        #[arg(long)]
        out: PathBuf,
        /// Trusted local compute DXIL. Defaults to the tiled version of the same shader.
        #[arg(long)]
        candidate: Option<PathBuf>,
        /// Even number of ABBA/BAAB blocks in each of A/A and A/B.
        #[arg(long, default_value_t = 24)]
        blocks: u32,
    },
    /// Summarise one PE image: headers, sections, imports, TLS, build id.
    Inspect {
        file: PathBuf,
        /// List every imported function.
        #[arg(long)]
        imports: bool,
        /// List every exported function.
        #[arg(long)]
        exports: bool,
    },
    /// Aggregate the imports of every PE image under the given paths and
    /// show which ones our runtime covers. Defaults to the game directory
    /// (`LARP_GAME_DIR`).
    Census {
        paths: Vec<PathBuf>,
        /// Do not count host pass-through as covered.
        #[arg(long)]
        strict: bool,
        /// List every missing `dll!function`, most used first.
        #[arg(long)]
        missing: bool,
    },
    /// List the `dll!export` pairs an import library describes.
    LibExports {
        lib: PathBuf,
        /// List every export, not just per-DLL counts.
        #[arg(long)]
        list: bool,
    },
    /// Find shader containers in files or directories (also inside engine
    /// archives, if uncompressed) and report their layout.
    ShaderInfo {
        paths: Vec<PathBuf>,
        /// Print one line per container found.
        #[arg(long)]
        verbose: bool,
        /// Also list the decoded native instructions (implies --verbose).
        #[arg(long)]
        disasm: bool,
    },
    /// Run every shader found (containers, SGD5 files) through the
    /// translator and report what it cannot handle yet.
    Translate {
        paths: Vec<PathBuf>,
        /// Check emitted DXIL with dxil.dll's validator (`LARP_DXIL`,
        /// else the newest Windows SDK's).
        #[arg(long)]
        validate: bool,
        /// Also create a host D3D12 pipeline for each emitted shader.
        #[arg(long)]
        pipelines: bool,
        /// Print one line per program and outcome.
        #[arg(long)]
        list: bool,
        /// Worker threads (default: every logical core; with --pipelines
        /// 3/4 of them, 2 to 24, fewer on low commit headroom).
        #[arg(long)]
        jobs: Option<usize>,
    },
    /// Pre-warm the gameplay disk shader cache (`LARP_CACHE_DIR/shaders`)
    /// using the exact same host device limits and cache key as `larp run`.
    /// With `--native`, prepares the native PC version's shaders and pipelines instead.
    PrepareShaders {
        paths: Vec<PathBuf>,
        /// Also warm host D3D12 pipelines for each translated shader (alias for full).
        #[arg(long, conflicts_with = "prepare_mode")]
        pipelines: bool,
        /// Choose offline preparation. Without either flag, only translate shaders.
        #[arg(long, value_enum)]
        prepare_mode: Option<translate::PrepareMode>,
        /// Worker threads. Pipeline checks default to 3/4 of logical CPUs,
        /// capped at 24 (8 on AMD). Low memory can reduce concurrency.
        #[arg(long)]
        jobs: Option<usize>,
        /// Prepare the native PC version's shaders and pipelines instead of classic.
        #[arg(long, conflicts_with_all = ["pipelines", "prepare_mode"])]
        native: bool,
    },
    /// Prepare, map and bind a title executable; with --execute, run it.
    Run {
        exe: PathBuf,
        /// What unimplemented imports do when called.
        #[arg(long, value_enum, default_value_t = Unimplemented::Trap)]
        unimplemented: Unimplemented,
        /// Disable host pass-through (everything must be implemented by us).
        #[arg(long)]
        strict: bool,
        /// Actually start the title. Without it, stop after binding.
        #[arg(long)]
        execute: bool,
        /// The console model the title sees (device type, memory).
        #[arg(long, value_enum, default_value_t = Console::SeriesX)]
        console: Console,
        /// Target in MB for lowering texture and geometry category budgets,
        /// relative to the console's streaming pool. The native total pool
        /// stays available for required loads. The title drops levels to fit
        /// the category targets.
        #[arg(long, value_name = "MB")]
        stream_budget: Option<u64>,
        /// The budget of the card's memory the layer goes by, in MB, in
        /// place of the system's where it is lower: for a card other
        /// programs share, or to run as a smaller card.
        #[arg(long, value_name = "MB")]
        card_budget: Option<u64>,
        /// Arguments for the title, after `--` (it reads the whole command
        /// line; a title that relaunches itself passes some).
        #[arg(last = true)]
        title_args: Vec<String>,
    },
    /// Make the native version's list of the game's pipelines from those this
    /// PC's sessions wrote (`native/docs/PC_SYSTEM.md`); a start does this by itself.
    #[command(hide = true)]
    PipelineList {
        out: PathBuf,
        /// The lists to take (default: those in the cache).
        from: Vec<PathBuf>,
        /// The title's executable, for the shadow maps' other sizes.
        #[arg(long)]
        game: Option<PathBuf>,
        /// Compare what is made with this list.
        #[arg(long)]
        against: Option<PathBuf>,
        /// Make a list for a build to carry (`TEQUILA_NATIVE_LIST`).
        #[arg(long, requires = "from")]
        carry: bool,
    },
    /// Show the paths the environment gives (`LARP_GAME_DIR`,
    /// `LARP_CACHE_DIR`, `LARP_DATA_DIR`) and check them.
    Config,
    /// Put NVIDIA's shader heap setting into this program's driver profile
    /// (`larp-gpu` `nvprofile.rs`). Exit code 0 set, 1 failed, 2 needs
    /// administrator rights, 3 nothing to do here.
    // VILauncher reports the hyphenated spelling (#668).
    #[command(visible_alias = "nv-profile")]
    Nvprofile {
        /// Use this user's DXCache folder even when elevation changes LOCALAPPDATA.
        #[arg(long, value_name = "PATH")]
        dxcache_dir: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Unimplemented {
    Trap,
    Zero,
}

#[derive(Clone, Copy, ValueEnum)]
enum Console {
    SeriesX,
    SeriesS,
}

include!(concat!(env!("OUT_DIR"), "/raw_shadow_programs.rs"));

fn main() -> Result<()> {
    let purge_delay = tune_mimalloc_purge_delay();
    // Parts of a native start in processes of their own (`native`).
    if let Some(code) = native::helper() {
        std::process::exit(code);
    }
    // The native version, left for the classic one: the start it came from goes on.
    let Some(arguments) = native::arguments() else {
        return Ok(());
    };
    larp_core::ram_hooks::register_post_warmup(post_warmup_mimalloc_collect);
    larp_gpu::pipeline::set_post_warmup(|| {
        let _ = larp_core::ram_hooks::run_post_warmup_once();
    });
    larp_gpu::shader_replace::set_built_in_raw(RAW_SHADOW_PROGRAMS);
    larp_core::logging::init();
    report_mimalloc_purge_delay(&purge_delay);
    struct LogFlushGuard;
    impl Drop for LogFlushGuard {
        fn drop(&mut self) {
            larp_core::logging::flush();
        }
    }
    let _log_flush = LogFlushGuard;
    // The baseline launcher inspects this marker before starting a v3 binary
    // on older CPUs. Leave custom builds targeting a lower baseline alone.
    #[cfg(all(
        target_arch = "x86_64",
        target_feature = "avx2",
        target_feature = "bmi1",
        target_feature = "bmi2",
        target_feature = "f16c",
        target_feature = "fma",
        target_feature = "lzcnt",
        target_feature = "movbe",
        target_feature = "popcnt",
        target_feature = "sse4.2",
        target_feature = "cmpxchg16b",
    ))]
    std::hint::black_box("VODKA-CPU:x86-64-v3;");
    // Logs the whole marker so link-time optimisation cannot drop its text.
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        build = std::hint::black_box(BUILD_ID),
        "tequila build"
    );
    larp_tracy::thread_name("larp-main");
    larp_tracy::wait_for_profiler();
    let cli = Cli::try_parse_from(arguments).unwrap_or_else(|error| {
        larp_core::logging::flush();
        error.exit()
    });
    match cli.command {
        Command::Vehicles { directory, stock, prepare, output } => vehicles::inspect(directory, stock, prepare, output),
        #[cfg(feature = "replay")]
        Command::ReplayTables { capture, out, iterations, workers } => {
            larp_gpu::tablefill::replay::run(&capture, &out, iterations, workers)
                .map_err(anyhow::Error::msg)
        }
        #[cfg(feature = "replay")]
        Command::Replay { capture, out, candidate, blocks } => {
            larp_gpu::sharpen::replay::run(&capture, &out, candidate.as_deref(), blocks)
                .map_err(anyhow::Error::msg)
        }
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        Command::Census {
            paths,
            strict,
            missing,
        } => census::run(paths, strict, missing),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        Command::Translate {
            paths,
            validate,
            pipelines,
            list,
            jobs,
        } => {
            // `LARP_VIEW_LIMIT=<null slot>`: translate as on a host whose view heap is capped
            // there, with the end of the title's slots that follows from it.
            if let Some(n) = std::env::var("LARP_VIEW_LIMIT").ok().and_then(|v| v.parse().ok()) {
                larp_hle::translate_as_host(n);
            }
            if pipelines {
                larp_loader::report_unhandled_crashes();
            }
            translate::run(paths, validate, pipelines, list, jobs)
        }
        Command::PrepareShaders {
            paths,
            pipelines,
            prepare_mode,
            jobs,
            native,
        } => {
            use translate::PrepareMode;
            // Include the faulting module in the launcher's current-run diagnostics.
            larp_loader::report_unhandled_crashes();
            native::own_runtime();
            if native
                || (!pipelines
                    && prepare_mode.is_none()
                    && std::env::var("LARP_ENGINE")
                        .is_ok_and(|v| v.trim().eq_ignore_ascii_case("native")))
            {
                return native::prepare_shaders(&paths, jobs);
            }
            let mode = prepare_mode.unwrap_or(if pipelines { PrepareMode::Full } else { PrepareMode::Fast });
            translate::prepare_shaders(paths, mode, jobs)
        }
        Command::Run {
            exe,
            unimplemented,
            strict,
            execute,
            console,
            stream_budget,
            card_budget,
            title_args,
        } => {
            let session = if execute { vehicles::start()? } else { None };
            let deferred_mods = if execute {
                native::own_runtime();
                let run = native::Run {
                    game: &exe,
                    series_s: matches!(console, Console::SeriesS),
                    stream_budget,
                    card_budget,
                    arguments: &title_args,
                };
                if let native::Start::Over(code) = native::start(&run) {
                    drop(session);
                    larp_core::logging::flush();
                    std::process::exit(code);
                }
                // A title that relaunched itself: the old process must be gone first.
                larp_hle::modules::lifecycle::wait_for_previous();
                native::alone_with_the_saves(&exe)?;
                if let Some(mounted) = session {
                    larp_hle::modules::lifecycle::set_vehicle_session(Some(Box::new(mounted)));
                }
                // Also covers unlisted resolutions with the ultrawide toggle off.
                larp_ultrawide::defer_until_image_ready();
                mods::start_ultrawide(exe.parent());
                mods::load_early()
            } else {
                mods::DeferredMods::default()
            };
            let result = run::run(&exe, unimplemented, strict, execute, console, stream_budget, card_budget, &title_args, deferred_mods);
            larp_hle::modules::lifecycle::set_vehicle_session(None);
            result
        }
        Command::PipelineList { out, from, game, against, carry } => {
            native::pipeline_list(&out, from, game, against.as_deref(), carry)
        }
        Command::Config => show_config(),
        Command::Nvprofile { dxcache_dir } => {
            let status = larp_hle::nvprofile::command_with_dxcache(dxcache_dir);
            larp_core::logging::flush();
            std::process::exit(status)
        }
    }
}

fn show_config() -> Result<()> {
    let cfg = larp_core::Config::load()?;
    let game = match &cfg.game_dir {
        Some(p) if p.exists() => format!("{}", p.display()),
        Some(p) => format!("{}  (does not exist)", p.display()),
        None => "(not set)".to_owned(),
    };
    println!("game_dir    : {game}");
    println!("cache_dir   : {}", cfg.cache_dir.display());
    println!("data_dir    : {}", cfg.data_dir.display());
    for p in cfg.game_dir.iter().chain([&cfg.cache_dir, &cfg.data_dir]) {
        if let Err(e) = larp_core::ensure_outside_repo(p) {
            println!("POLICY VIOLATION: {e}");
        }
    }
    Ok(())
}

/// Paths given on the command line, or the game directory (`LARP_GAME_DIR`).
pub(crate) fn default_paths(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    if !paths.is_empty() {
        return Ok(paths);
    }
    let game = larp_core::Config::load()?.game_dir;
    anyhow::ensure!(game.is_some(), "no paths given and LARP_GAME_DIR is not set");
    Ok(game.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::error::ErrorKind;

    #[test]
    fn nvprofile_answers_to_nv_profile_too() {
        for name in ["nvprofile", "nv-profile"] {
            let cli = Cli::try_parse_from(["vodka", name]).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(matches!(cli.command, Command::Nvprofile { dxcache_dir: None }), "{name}");
            let dir = r"C:\Users\User A\AppData\Local\larp\dxcache";
            let cli = Cli::try_parse_from(["tequila", name, "--dxcache-dir", dir]).unwrap();
            assert!(matches!(cli.command, Command::Nvprofile { dxcache_dir: Some(path) } if path == PathBuf::from(dir)));
            assert!(Cli::try_parse_from(["tequila", name, "--dxcache-dir"]).is_err());
            let help = Cli::try_parse_from(["vodka", name, "--help"]).err().expect("subcommand help");
            assert_eq!(help.kind(), ErrorKind::DisplayHelp, "{name}");
        }
        assert!(Cli::try_parse_from(["vodka", "nv_profile"]).is_err());
    }

    #[test]
    fn nvprofile_alias_is_visible_in_help() {
        let help = Cli::try_parse_from(["vodka", "--help"]).err().expect("top-level help");
        assert_eq!(help.kind(), ErrorKind::DisplayHelp);
        let text = help.to_string();
        assert!(text.split_whitespace().any(|word| word == "nvprofile"), "{text}");
        assert!(text.contains("nv-profile"), "{text}");
    }

    #[test]
    fn prepare_shaders_accepts_native_flag() {
        let cli = Cli::try_parse_from(["tequila", "prepare-shaders", "C:/game", "--native"]).unwrap();
        assert!(matches!(cli.command, Command::PrepareShaders { native: true, .. }));
        assert!(Cli::try_parse_from(["tequila", "prepare-shaders", "--native", "--pipelines"]).is_err());
        assert!(Cli::try_parse_from(["tequila", "prepare-shaders", "--native", "--prepare-mode", "balanced"]).is_err());
        let classic = Cli::try_parse_from(["tequila", "prepare-shaders"]).unwrap();
        assert!(matches!(classic.command, Command::PrepareShaders { native: false, .. }));
    }
}

#[cfg(test)]
mod mimalloc_option_tests {
    use super::*;

    #[test]
    fn purge_delay_option_index_reads_its_default_and_round_trips() {
        let original = unsafe { mi_option_get(MI_OPTION_PURGE_DELAY) };
        if explicit_purge_delay().is_none() {
            assert_eq!(original, MI_DEFAULT_PURGE_DELAY_MS);
        }
        unsafe { mi_option_set(MI_OPTION_PURGE_DELAY, 37) };
        assert_eq!(unsafe { mi_option_get(MI_OPTION_PURGE_DELAY) }, 37);
        unsafe { mi_option_set(MI_OPTION_PURGE_DELAY, original) };
        assert_eq!(unsafe { mi_option_get(MI_OPTION_PURGE_DELAY) }, original);
        drop(vec![1u8; 4 << 20]);
        unsafe { mi_collect(true) };
    }

    #[test]
    fn only_hosts_up_to_16_gib_without_an_explicit_delay_lower_it() {
        for (explicit, ram, lowered) in [
            (None, Some(8), true),
            (None, Some(15), true),
            (None, Some(16), true),
            (None, Some(17), false),
            (None, Some(23), false),
            (None, Some(31), false),
            (None, Some(63), false),
            (None, Some(0), false),
            (None, None, false),
            (Some("1000"), Some(15), false),
            (Some("0"), Some(8), false),
        ] {
            assert_eq!(wants_low_ram_purge_delay(explicit, ram), lowered, "{explicit:?} {ram:?}");
        }
    }

    #[test]
    fn post_warmup_collect_runs_and_reads_working_set() {
        let held: Vec<Vec<u8>> = (0..64).map(|i| vec![i as u8; 64 << 10]).collect();
        drop(held);
        post_warmup_mimalloc_collect();
        if cfg!(windows) {
            assert!(private_working_set().is_some_and(|(_, bytes)| bytes > 0));
        }
    }

    #[test]
    fn working_set_samples_compare_only_when_both_read_one_counter() {
        assert_eq!(
            comparable_samples(Some(("private_ws", 900)), Some(("private_ws", 400))),
            Some(("private_ws", 900, 400))
        );
        assert_eq!(comparable_samples(Some(("private_ws", 900)), Some(("pagefile", 400))), None);
        assert_eq!(comparable_samples(Some(("pagefile", 900)), Some(("private_ws", 400))), None);
        assert_eq!(comparable_samples(None, Some(("private_ws", 400))), None);
        assert_eq!(comparable_samples(Some(("private_ws", 900)), None), None);
    }
}
