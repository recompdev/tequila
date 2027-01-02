//! `tequila-modtool`: checks a Tequila folder's mods from outside the game.

mod bisect;
mod crashes;
mod exe_install;
mod gui;
mod hitch;
mod install;
mod json;
mod manifest;
mod pe;
mod scan;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow};
use clap::{Parser, Subcommand, ValueEnum};

use crate::json::{Value, obj, strings};

/// The version, with the build it is from.
fn version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let build = option_env!("TEQUILA_BUILD_ID").unwrap_or("dev");
        format!("{} (build {build})", env!("CARGO_PKG_VERSION"))
    })
}

#[derive(Parser)]
#[command(
    name = "tequila-modtool",
    version = version(),
    about = "Tequila Mod Compatibility Tool",
    args_conflicts_with_subcommands = true,
    after_help = "Exit codes: 0 success; 1 an error, or a check that did not pass; 2 the command line was not understood."
)]
struct Cli {
    /// Open the window on this folder (what dropping a folder onto the program does).
    folder: Option<PathBuf>,
    /// Without one, the window opens.
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Open the window (also what happens without a command).
    Gui { root: Option<PathBuf> },
    /// Say what the crash logs of a Tequila folder point at.
    Crashes {
        root: PathBuf,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// List every mod file of a Tequila folder with its role and problems.
    Scan {
        root: PathBuf,
        /// Print JSON.
        #[arg(long)]
        json: bool,
        /// Also look here for the DLLs that mods need.
        #[arg(long)]
        game_dir: Option<PathBuf>,
        /// Also list the data JSON files of mods (presets, translations, caches).
        #[arg(long)]
        all: bool,
    },
    /// Look closely at one .dll, .asi or .json file.
    Verify {
        file: PathBuf,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Check a tequila.mod.json (schema 2). Exits with 1 if it is not valid.
    ManifestCheck { manifest: PathBuf },
    /// Find the mods behind a failure over several starts of the game.
    Bisect {
        action: Action,
        /// The Tequila folder.
        #[arg(long)]
        root: PathBuf,
        /// How the last run went (for `mark`).
        #[arg(long)]
        verdict: Option<Answer>,
        /// The run the verdict is about; `mark` refuses a stale one.
        #[arg(long)]
        run: Option<usize>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Look for long and periodic frames in a log.
    HitchCheck {
        log: PathBuf,
        /// Print JSON.
        #[arg(long)]
        json: bool,
        /// Frames longer than this count.
        #[arg(long, default_value_t = 100.0)]
        min_ms: f64,
        /// Seconds after the log begins that count as loading.
        #[arg(long, default_value_t = 60.0)]
        skip_secs: f64,
    },
    /// Put mod files (archives, folders or single files) where they belong.
    Install {
        #[arg(required = true)]
        sources: Vec<PathBuf>,
        /// The Tequila folder.
        #[arg(long)]
        root: PathBuf,
        /// Only say what would happen.
        #[arg(long)]
        dry_run: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Say what a `.exe`, `.cmd` or `.bat` mod installer is, without running it.
    ExeInspect {
        exe: PathBuf,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Run a `.exe`, `.cmd` or `.bat` mod installer and record what it changes in the Tequila folder. Only for installers you trust.
    ExeRun {
        exe: PathBuf,
        /// The Tequila folder.
        #[arg(long)]
        root: PathBuf,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Move a mod file into its folder's `removed` folder.
    Remove {
        /// Relative to the root, such as `mods/name.dll`.
        path: String,
        /// The Tequila folder.
        #[arg(long)]
        root: PathBuf,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Write an anonymized health report for a bug report.
    Report {
        root: PathBuf,
        /// Write to this new file instead of printing.
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum Action {
    Start,
    Status,
    Mark,
    Stop,
}

#[derive(Clone, Copy, ValueEnum)]
enum Answer {
    Fail,
    Pass,
    Unsure,
}

fn fast_id(data: &[u8]) -> String {
    blake3::hash(data).to_hex().to_string()
}

fn scan_folder(root: &Path, game_dir: Option<&Path>, all: bool) -> Result<scan::Report> {
    let report = if all {
        scan::scan_all(root, game_dir, true, fast_id)
    } else {
        scan::scan(root, game_dir, fast_id)
    };
    report.with_context(|| format!("cannot scan {}", root.display()))
}

fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))
}

/// Names out of a file, joined, with anything that could steer the terminal escaped.
fn printable(names: &[String]) -> String {
    let names: Vec<String> = names.iter().map(|n| n.escape_debug().to_string()).collect();
    names.join(", ")
}

/// The folder a file lies in; `.` for a bare name.
fn folder_of(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn verify(file: &Path, as_json: bool) -> Result<()> {
    let data = read(file)?;
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .context("not a file")?;
    let parent = folder_of(file);
    let folder = std::path::absolute(parent)?
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let mut folders = vec![parent.to_owned()];
    folders.extend(
        parent
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .into_iter()
            .flat_map(|p| [p.to_owned(), p.join("native")]),
    );
    let mut info = scan::inspect(&name, &folder, &data, &folders, fast_id);
    // A file asked about by name is a manifest if it says it is one.
    if scan::extension(&name) == "json"
        && !name.to_ascii_lowercase().ends_with("tequila.mod.json")
        && manifest::claims(&name, &String::from_utf8_lossy(&data))
    {
        let checked = match manifest::decode(data.clone()) {
            Ok(text) => manifest::check_text(&text),
            Err(why) => manifest::Checked {
                errors: vec![why],
                ..Default::default()
            },
        };
        info.warnings.extend(
            checked
                .errors
                .iter()
                .chain(&checked.warnings)
                .map(|e| format!("manifest: {e}")),
        );
    }
    if as_json {
        println!("{}", info.to_json(true).pretty());
        return Ok(());
    }
    println!(
        "{name}: {} bytes, {}, role {}, {}",
        info.size,
        info.pe.as_ref().map_or("non-PE", |pe| pe.arch.name()),
        info.role,
        info.badge
    );
    println!("SHA-256 {}\nBLAKE3  {}", info.sha256, info.fast_id);
    if let Some(pe) = &info.pe {
        println!("Sections:");
        for s in &pe.sections {
            let rights = format!(
                "{}{}",
                if s.flags & pe::WRITE != 0 { "W" } else { "-" },
                if s.flags & pe::EXECUTE != 0 { "X" } else { "-" }
            );
            println!(
                "  {:<8} {:>10} raw {:>10} virtual {rights} entropy {:.2}",
                s.name.escape_debug().to_string(),
                s.raw_size,
                s.virtual_size,
                s.entropy
            );
        }
        println!("Imports:");
        for i in &pe.imports {
            println!(
                "  {}{}: {}",
                i.dll.escape_debug(),
                if i.delayed { " (delayed)" } else { "" },
                printable(&i.functions)
            );
        }
        println!("Exports: {}", printable(&pe.exports));
    }
    for warning in &info.warnings {
        println!("! {warning}");
    }
    for hint in &info.hints {
        println!("Hint: {hint}");
    }
    Ok(())
}

/// Returns whether the manifest is valid.
fn manifest_check(path: &Path) -> Result<bool> {
    if !path.is_file() {
        return Err(anyhow!("cannot read {}", path.display()));
    }
    let mut checked = match manifest::read_text(path) {
        Ok(text) => manifest::check_text(&text),
        Err(why) => manifest::Checked {
            errors: vec![why],
            ..Default::default()
        },
    };
    let listed = checked.manifest.iter().flat_map(|m| &m.files);
    let absent: Vec<String> = listed
        .filter(|f| !folder_of(path).join(&f.path).is_file())
        .map(|f| format!("`{}` is not beside the manifest", f.path))
        .collect();
    checked.warnings.extend(absent);
    println!("{}", checked.to_json().pretty());
    Ok(checked.errors.is_empty())
}

/// Takes the game folder and the user's name out of every string.
fn redact(value: &mut Value, root: &Path) {
    match value {
        Value::Str(s) => *s = scan::anonymize_with_root(s, root),
        Value::Arr(items) => items.iter_mut().for_each(|v| redact(v, root)),
        Value::Obj(members) => members.iter_mut().for_each(|(k, v)| {
            *k = scan::anonymize_with_root(k, root);
            redact(v, root);
        }),
        _ => {}
    }
}

fn error_value(why: impl Into<String>) -> Value {
    obj([("error", json::str(why))])
}

/// What the scan adds to a report: a summary, the conflicts and the files.
fn scan_parts(root: &Path) -> (Value, Value, Value) {
    let scan = match scan_folder(root, None, false) {
        Ok(scan) => scan,
        Err(why) => return (Value::Null, Value::Null, error_value(format!("{why:#}"))),
    };
    let number = |n: usize| Value::Int(n as i64);
    let count =
        |f: &dyn Fn(&scan::FileInfo) -> bool| number(scan.files.iter().filter(|i| f(i)).count());
    let summary = obj([
        ("files", count(&|_| true)),
        ("with_warnings", count(&|i| !i.warnings.is_empty())),
        ("missing_dependencies", count(&|i| !i.missing.is_empty())),
        ("x86", count(&|i| i.badge == "Incompatible (x86)")),
        ("notes", strings(&scan.notes)),
    ]);
    let conflicts = obj([
        ("duplicates", number(scan.duplicates.len())),
        ("name_collisions", number(scan.collisions.len())),
        ("enabled", count(&|i| i.enabled)),
        ("disabled", count(&|i| !i.enabled)),
    ]);
    (summary, conflicts, scan.to_json())
}

fn report(root: &Path, out: Option<&Path>) -> Result<()> {
    if !root.is_dir() {
        return Err(anyhow!("{} is not a folder", root.display()));
    }
    let full = std::path::absolute(root)?;
    let (summary, conflicts, scan) = scan_parts(root);
    let log = root.join("native/tequila-native.log");
    let hitches = if log.is_file() {
        hitch::analyse_file(&log, hitch::Options::default())
            .map_or_else(|why| error_value(why.to_string()), |found| found.to_json())
    } else {
        Value::Null
    };
    let (mod_hitches, warnings) = hitch::host_mod_hitches(root);
    let bisect = match bisect::summary(root) {
        Value::Str(why) => error_value(why),
        state => state,
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut bundle = obj([
        ("tool", json::str("tequila-modtool")),
        ("version", json::str(env!("CARGO_PKG_VERSION"))),
        (
            "build",
            json::str(option_env!("TEQUILA_BUILD_ID").unwrap_or("dev")),
        ),
        ("unix_time", Value::Int(now)),
        ("root", json::str("%GAME%")),
        ("summary", summary),
        ("conflicts", conflicts),
        ("scan", scan),
        ("bisect", bisect),
        ("crashes", crashes::analyze(root).to_json()),
        ("hitches", hitches),
        ("mod_hitches", mod_hitches),
        ("warnings", strings(&warnings)),
    ]);
    redact(&mut bundle, &full);
    scan::anonymize(&mut bundle, std::env::var("USERPROFILE").ok().as_deref());
    match out {
        Some(out) => {
            // A report never takes the place of another file.
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(out)
                .with_context(|| format!("cannot create {}", out.display()))?;
            if let Err(why) = std::io::Write::write_all(&mut file, bundle.pretty().as_bytes()) {
                drop(file);
                // Made just now; the error to report is the first one.
                let _ = std::fs::remove_file(out);
                return Err(why).with_context(|| format!("cannot write {}", out.display()));
            }
            println!("Report written to {}", out.display());
        }
        None => println!("{}", bundle.pretty()),
    }
    Ok(())
}

/// Adds the warnings a bisect action said in words to those of the status.
fn add_warnings(status: &mut bisect::Status, said: &str) {
    for line in said.lines() {
        let warning = match line.strip_prefix("Warning: ") {
            Some(warning) => warning,
            None if line.starts_with("A move had been interrupted") => line,
            None => continue,
        };
        if !status.warnings.iter().any(|w| w == warning) {
            status.warnings.push(warning.to_owned());
        }
    }
}

fn bisect_command(
    action: Action,
    root: &Path,
    verdict: Option<Answer>,
    run: Option<usize>,
) -> Result<String, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    match action {
        Action::Start => bisect::start(root),
        Action::Status => bisect::status(root),
        Action::Stop => bisect::stop(root),
        Action::Mark => {
            let verdict = match verdict.ok_or("`bisect mark` needs --verdict fail|pass|unsure")? {
                Answer::Fail => bisect::Verdict::Fail,
                Answer::Pass => bisect::Verdict::Pass,
                Answer::Unsure => bisect::Verdict::Unsure,
            };
            bisect::mark(root, verdict, run)
        }
    }
}

/// Names from an archive are printed with their control characters escaped, so they cannot steer the console.
fn printable_text(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() {
                c.escape_default().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// Opens the window. Started by a double-click there is no console to read an error from, so it is also shown in a box.
fn open_window(root: Option<PathBuf>) -> Result<()> {
    #[cfg(windows)]
    detach_own_console();
    gui::run(root).inspect_err(|why| {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Tequila Mod Tool")
            .set_description(format!("{why:#}"))
            .show();
    })
}
#[cfg(windows)]
fn detach_own_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleProcessList(list: *mut u32, count: u32) -> u32;
        fn FreeConsole() -> i32;
    }
    let mut pid = [0u32; 2];
    // On older Windows without `consoleAllocationPolicy=detached`, drop the console when launched by double-click.
    unsafe {
        if GetConsoleProcessList(pid.as_mut_ptr(), 2) == 1 {
            FreeConsole();
        }
    }
}

fn run(cli: Cli) -> Result<bool> {
    let Some(command) = cli.command else {
        open_window(cli.folder)?;
        return Ok(true);
    };
    match command {
        Commands::Gui { root } => open_window(root)?,
        Commands::Crashes { root, json } => {
            if !root.is_dir() {
                return Err(anyhow!("{} is not a folder", root.display()));
            }
            let found = crashes::analyze(&root);
            if json {
                println!("{}", found.to_json().pretty());
            } else {
                print!("{}", found.summary());
            }
        }
        Commands::Scan {
            root,
            json,
            game_dir,
            all,
        } => {
            let report = scan_folder(&root, game_dir.as_deref(), all)?;
            if json {
                println!("{}", report.to_json().pretty());
            } else {
                print!("{}", report.table());
            }
        }
        Commands::Verify { file, json } => verify(&file, json)?,
        Commands::ManifestCheck { manifest } => return manifest_check(&manifest),
        Commands::Bisect {
            action,
            root,
            verdict,
            run,
            json,
        } => {
            let said = bisect_command(action, &root, verdict, run);
            if json {
                let mut status = bisect::report(&root);
                match said {
                    Ok(said) => add_warnings(&mut status, &said),
                    Err(why) => {
                        status.ok = false;
                        status.error = Some(why);
                    }
                }
                println!("{}", status.to_json().pretty());
                return Ok(status.ok);
            }
            print!("{}", said.map_err(|why| anyhow!(why))?);
        }
        Commands::HitchCheck {
            log,
            json,
            min_ms,
            skip_secs,
        } => {
            let options = hitch::Options { min_ms, skip_secs };
            let found = hitch::analyse_file(&log, options)
                .with_context(|| format!("cannot read {}", log.display()))?;
            if json {
                println!("{}", found.to_json().pretty());
            } else {
                print!("{}", found.text(options));
            }
        }
        Commands::Install {
            sources,
            root,
            dry_run,
            json,
        } => {
            let done = install::install(&root, &sources, !dry_run);
            if json {
                println!("{}", done.to_json().pretty());
            } else {
                for item in &done.items {
                    println!(
                        "{:<7} {} -> {} ({})",
                        item.action.name(),
                        printable_text(&item.source),
                        printable_text(&item.dest),
                        printable_text(&item.reason)
                    );
                }
                for warning in &done.warnings {
                    println!("! {}", printable_text(warning));
                }
                for blocker in &done.blockers {
                    println!("Blocked: {}", printable_text(blocker));
                }
                if let Some(why) = &done.error {
                    eprintln!("error: {}", printable_text(why));
                } else if done.applied {
                    println!("Installed.");
                } else {
                    println!("Nothing was written.");
                }
            }
            // Nothing is taken from an installer that was not run.
            let waiting = done
                .items
                .iter()
                .any(|item| item.action == install::Action::RunExe);
            return Ok(done.ok() && !waiting);
        }
        Commands::ExeInspect { exe, json } => match exe_install::inspect(&exe) {
            Ok(info) if json => println!("{}", info.to_json().pretty()),
            Ok(info) => {
                println!(
                    "{}: {} bytes, {}, {}",
                    info.name.escape_debug(),
                    info.size,
                    info.arch,
                    if info.signed_table {
                        "carries a signature (not verified)"
                    } else {
                        "not signed"
                    }
                );
                println!("SHA-256 {}", info.sha256);
                if let (Some(kind), Some(offset)) = (info.sfx_kind, info.sfx_offset) {
                    println!("Self-extracting {kind} archive at byte {offset}");
                }
            }
            Err(why) if json => {
                println!("{}", error_value(why).pretty());
                return Ok(false);
            }
            Err(why) => return Err(anyhow!(why)),
        },
        Commands::ExeRun { exe, root, json } => match exe_install::run_and_track(&root, &exe) {
            Ok(done) if json => println!("{}", done.to_json().pretty()),
            Ok(done) => {
                for (what, files) in [
                    ("added", &done.added),
                    ("modified", &done.modified),
                    ("deleted", &done.deleted),
                ] {
                    for file in files {
                        println!("{what:<8} {}", file.escape_debug());
                    }
                }
                for warning in &done.warnings {
                    println!("! {}", warning.escape_debug());
                }
                if done.package_id.is_empty() {
                    println!("No package was recorded.");
                } else {
                    println!("Recorded as package {}.", done.package_id);
                }
            }
            Err(why) if json => {
                println!("{}", error_value(why).pretty());
                return Ok(false);
            }
            Err(why) => return Err(anyhow!(why)),
        },
        Commands::Remove { path, root, json } => {
            let done = install::remove(&root, &path);
            if json {
                println!("{}", done.to_json().pretty());
            } else if let Some(why) = &done.error {
                eprintln!("error: {why}");
            } else {
                println!("Moved {} to {}", done.removed, done.backup);
            }
            return Ok(done.ok());
        }
        Commands::Report { root, out } => report(&root, out.as_deref())?,
    }
    Ok(true)
}

/// Makes later `LoadLibrary` calls search System32 only, so a DLL planted beside the tool is not picked up. The DLLs in the import
/// table are loaded before `main`; `/DEPENDENTLOADFLAG:0x800` (see `build.rs`) covers those on Windows 10 1607 and later.
#[cfg(windows)]
fn restrict_dll_search() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetDefaultDllDirectories(flags: u32) -> i32;
    }
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;
    // SAFETY: takes a flag by value and touches no memory of ours.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        eprintln!("warning: cannot restrict where DLLs are loaded from");
    }
}

fn main() -> ExitCode {
    #[cfg(windows)]
    restrict_dll_search();
    match run(Cli::parse()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(why) => {
            eprintln!("error: {why:#}");
            ExitCode::FAILURE
        }
    }
}
