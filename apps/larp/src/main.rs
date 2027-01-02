//! `larp`: the command-line front end.
//!
//! Every command reads the user's own files and writes only to stdout or to
//! the user's cache directory (outside the repository).

// The other files of this folder are of the Classic version, which is no longer built (since 2.0; its last release is 2.0.0-legacy).

mod agility;
mod host;
mod inspect;
mod native;
/// Classic's file as it is: what it writes is for the native program too, which has Classic's name.
#[path = "../../../crates/larp-gpu/src/nvprofile.rs"]
#[allow(dead_code)]
mod nvprofile;
#[cfg(test)]
mod past_fixes;
mod reflex;
mod shader;
mod vehicles;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};

/// The process's allocator: mimalloc v3 (3.3.2), whose per-thread heaps
/// keep the translation workers from queueing on the system heap's locks.
/// Only Rust's global allocator goes through mimalloc.
#[global_allocator]
static HEAP: mimalloc::MiMalloc = mimalloc::MiMalloc;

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
    #[cfg(test)]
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
    /// Prepare the game's shaders and pipelines for this PC, without starting the game.
    PrepareShaders {
        paths: Vec<PathBuf>,
        /// Worker threads.
        #[arg(long)]
        jobs: Option<usize>,
        /// Has no effect: there is no other version any more. (A launcher before 2.0 says it.)
        #[arg(long, hide = true)]
        native: bool,
    },
    /// Fill the native PC version's Fast-Stream Cache (size Full) from the
    /// game's .ttpf texture files, without starting the game. Ctrl+C stops it;
    /// the next run goes on from there. Exit code 0 done, 1 failed, 3 stopped.
    PrebuildFastStream {
        /// The game's folder or executable (default: `LARP_GAME_DIR`).
        paths: Vec<PathBuf>,
        /// Only the texture files with this in their path.
        #[arg(long)]
        store: Option<String>,
        /// So many texture files at most.
        #[arg(long)]
        max_stores: Option<usize>,
    },
    /// Start the game: make what it needs on this PC, run it, and stay until it ends.
    Run {
        exe: PathBuf,
        /// Has to be there: without it nothing starts.
        #[arg(long, required = true)]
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
    /// Make the list of the game's pipelines from those this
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
enum Console {
    SeriesX,
    SeriesS,
}

fn main() -> Result<()> {
    let purge_delay = tune_mimalloc_purge_delay();
    // Parts of a native start in processes of their own (`native`).
    if let Some(code) = native::helper() {
        std::process::exit(code);
    }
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
    let cli = Cli::try_parse().unwrap_or_else(|error| {
        larp_core::logging::flush();
        error.exit()
    });
    match cli.command {
        Command::Vehicles { directory, stock, prepare, output } => vehicles::inspect(directory, stock, prepare, output),
        Command::Inspect {
            file,
            imports,
            exports,
        } => inspect::run(&file, imports, exports),
        Command::LibExports { lib, list } => inspect::lib_exports(&lib, list),
        Command::ShaderInfo {
            paths,
            verbose,
            disasm,
        } => shader::run(paths, verbose || disasm, disasm),
        Command::PrepareShaders { paths, jobs, native: _ } => {
            // Include the faulting module in the launcher's current-run diagnostics.
            larp_loader::report_unhandled_crashes();
            native::own_runtime();
            native::prepare_shaders(&paths, jobs)
        }
        Command::PrebuildFastStream { paths, store, max_stores } => {
            let code = native::prebuild_fast_stream(&paths, store.as_deref(), max_stores)?;
            larp_core::logging::flush();
            std::process::exit(code)
        }
        Command::Run { exe, execute: _, console, stream_budget, card_budget, title_args } => {
            native::own_runtime();
            let code = native::start(&native::Run {
                game: &exe,
                series_s: matches!(console, Console::SeriesS),
                stream_budget,
                card_budget,
                arguments: &title_args,
            });
            larp_core::logging::flush();
            std::process::exit(code)
        }
        Command::PipelineList { out, from, game, against, carry } => {
            native::pipeline_list(&out, from, game, against.as_deref(), carry)
        }
        Command::Config => show_config(),
        Command::Nvprofile { dxcache_dir } => {
            let status = nvprofile::command_with_dxcache(dxcache_dir);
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

    /// What launchers before 2.0 say, too: one of them may have been left beside this program.
    #[test]
    fn the_launchers_command_lines_are_read() {
        for line in [&["prepare-shaders", "C:/game"][..], &["prepare-shaders", "C:/game", "--native", "--jobs", "4"]] {
            let cli = Cli::try_parse_from([&["tequila"], line].concat()).unwrap_or_else(|e| panic!("{line:?}: {e}"));
            assert!(matches!(cli.command, Command::PrepareShaders { .. }), "{line:?}");
        }
        let run = ["tequila", "run", "C:/game/g.exe", "--execute", "--console", "series-s", "--stream-budget", "3000", "--", "-skipToIIS"];
        let cli = Cli::try_parse_from(run).unwrap();
        assert!(matches!(cli.command, Command::Run { console: Console::SeriesS, stream_budget: Some(3000), card_budget: None, title_args, .. } if title_args == ["-skipToIIS"]));
        assert!(Cli::try_parse_from(["tequila", "run", "C:/game/g.exe"]).is_err());
    }

    #[test]
    fn vehicle_preparation_is_a_separate_command() {
        let cli = Cli::try_parse_from(["tequila", "vehicles", "--directory", "cars", "--stock", "base", "--prepare", "--output", "cache"]).unwrap();
        assert!(matches!(cli.command, Command::Vehicles { directory: Some(dir), stock: Some(base), prepare: true, output: Some(out) }
            if dir == PathBuf::from("cars") && base == PathBuf::from("base") && out == PathBuf::from("cache")));
        assert!(Cli::try_parse_from(["tequila", "vehicles", "--output", "cache"]).is_err());
        assert!(Cli::try_parse_from(["tequila", "vehicles", "--execute"]).is_err());
    }

    #[test]
    fn the_classic_versions_commands_are_gone() {
        for name in ["translate", "census", "replay"] {
            assert!(Cli::try_parse_from(["tequila", name, "C:/game"]).is_err(), "{name}");
        }
        assert!(Cli::try_parse_from(["tequila", "prepare-shaders", "--prepare-mode", "full"]).is_err());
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
}
