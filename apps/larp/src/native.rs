//! The game as a Windows program of its own (`native/`, from Hustler by CoinTosser and Darner by C-GDev, both GPL-3.0-or-later): `tequila run <game>
//! --execute` makes that program from the player's own copy of the game and starts it instead of loading the console's. This start is Darner's
//! (`apps/darner/src/native.rs`), as are the parts below it.
//!
//! All of it lies in the folder `native` beside `tequila.exe`; nothing is ever written among the game's files:
//!
//! - `tequila_native.dll` and `tequila-native.exe` are carried in `tequila.exe` and written there ([`parts`]), and Microsoft's `D3D12Core.dll` is copied
//!   from Tequila's own `D3D12\`;
//! - `render.pack` is made there once from the game's files ([`making`]);
//! - `render.pipelines`, the list of the engine's pipelines, is no part of the game's files: only the game having run says it. It is made of what
//!   Tequila saw the engine create here, and of a list `tequila.exe` may carry ([`list`]);
//! - `tequila.exe`, the game's program, is made by `tequila-native.exe` at every start that finds another version of it;
//! - what this card's driver makes of the pipelines goes into the cache folder before the first play ([`prepare`]).
//!
//! `LARP_ENGINE` (`native`, `classic` or `auto`) chooses; with `auto`, or without it, `engine` in the native menu's file (`menu_style.ini` beside
//! `settings.ini`), and without that [`DEFAULT`]. Where the native version cannot be, the start is the classic one, with the reason in a line.
//!
//! This process stays while the game runs ([`follow`]): the launcher takes its end for the game's, and ends it to stop the game.

mod card;
mod follow;
mod list;
mod making;
mod parts;
mod prepare;
#[cfg(feature = "native-pack")]
mod programs;
mod rr;
mod saves;
mod window;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

pub(crate) use list::run as pipeline_list;
pub(crate) use saves::alone as alone_with_the_saves;
use window::{Look, Outcome};

/// Which version starts where nobody says which.
const DEFAULT: Engine = Engine::Classic;
const ENGINE: &str = "LARP_ENGINE";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Engine {
    Native,
    Classic,
}

/// The build of the game `native/` is for: the BLAKE3 of its executable (`native/`'s `title::BUILD`).
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
/// Its file.
const GAME: &str = "game_scarlett_master.exe";
/// The program made: NVIDIA's profile, which `tequila nvprofile` sets, goes by this name.
const PROGRAM: &str = "tequila.exe";
/// What the program's log says once all of ours is in place, and how long a start may take to get there.
const BEGINS: &str = "everything is in place; the game begins";
const START: Duration = Duration::from_secs(90);
/// Behind it the program is watched for so long: one that ends badly within it leaves the start to the classic version.
const WATCHED: Duration = Duration::from_secs(10);
/// Said where the classic version starts because the player wants it, not because the native one cannot: the launcher tells the two apart by this line.
const CHOSEN: &str = "native: classic chosen by the player";
/// What the folder needs beside the pack: the parts, and the game's program (115 MB) twice while a new one is written.
const PROGRAMS: u64 = 512 << 20;
/// So much of a disk is left alone unless the player says otherwise ([`spare`]).
const SPARE: u64 = 4 << 30;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What `tequila run` was given.
pub(crate) struct Run<'a> {
    pub(crate) game: &'a Path,
    pub(crate) series_s: bool,
    /// Both in MB.
    pub(crate) stream_budget: Option<u64>,
    pub(crate) card_budget: Option<u64>,
    /// For the game itself.
    pub(crate) arguments: &'a [String],
}

/// What became of the start.
pub(crate) enum Start {
    /// There is nothing left to do: the game ran, or the player did not want it to. With this process' exit code.
    Over(i32),
    /// The classic start goes on. (Why was said.)
    Classic,
}

static MAKING: Look = Look {
    title: "Preparing the game",
    about: "Made once from your own game files. It all stays on this PC.",
    play: "Start classic",
    play_about: "Start classic keeps what is made and starts the classic version this time.",
};
/// The same where no list of pipelines is there yet.
static MAKING_FIRST: Look = Look {
    title: "Preparing the game",
    about: "Made once from your own game files. This first session may stutter; later ones less.",
    play: "Start classic",
    play_about: "Start classic keeps what is made and starts the classic version this time.",
};
/// The same where a file of an earlier Tequila is there, which will do.
static UPDATING: Look = Look {
    title: "Preparing the game",
    about: "The game's shaders here were made by another Tequila. This one makes its own.",
    play: "Play now",
    play_about: "Play now keeps what is made and uses the old shaders; the next start goes on.",
};
static PREPARING: Look = Look {
    title: "Preparing the game",
    about: "Built once, so the game does not stop to make them while you play.",
    play: "Play now",
    play_about: "Play now keeps what is built; the rest is built after you close the game.",
};
/// Standalone shader/pipeline preparation (without launching the game afterward).
static PREPARE_MAKING: Look = Look {
    title: "Preparing native shaders",
    about: "Made once from your own game files. It all stays on this PC.",
    play: "",
    play_about: "",
};
static PREPARE_PIPELINES: Look = Look {
    title: "Preparing native shaders",
    about: "Built once, so the game does not stop to make them while you play.",
    play: "",
    play_about: "",
};

/// Prepares the native PC version's shaders (`render.pack`), executable (`native\tequila.exe`), and D3D12 pipelines
/// ahead of play without launching the game.
pub(crate) fn prepare_shaders(paths: &[PathBuf], jobs: Option<usize>) -> Result<()> {
    let beside = std::env::current_exe()?.parent().context("the folder of tequila.exe")?.to_owned();
    let folder = beside.join("native");
    prepare::stop_later(&folder);
    let config = larp_core::Config::load()?;
    let game = resolve_game_exe(paths, config.game_dir.as_deref())?;
    let title = game.parent().context("the game's folder")?;
    let settings = crate::translate::settings_path(&config, &[title.to_owned()]);
    let menu = settings.with_file_name("menu_style.ini");
    if parts::PARTS.is_empty() && !folder.is_dir() {
        bail!("this tequila.exe does not carry the native version, and there is no {}", folder.display());
    }
    println!("engine         native (prepare-shaders)");
    let asked = |variable: &str, file: &Path, key: &str| std::env::var(variable).ok().filter(|v| !v.trim().is_empty()).or_else(|| kept(file, key));
    let threads = match jobs {
        Some(n) if n > 0 => n.max(2),
        _ => threads(asked("LARP_PRELOAD_JOBS", &menu, "preload_workers").as_deref()),
    };
    let cvv = is_on(asked("LARP_CVV", &settings, "nvapi_cvv").as_deref());
    let own = std::env::var_os("LARP_LOG_FILE").map(PathBuf::from).filter(|log| log.is_absolute());
    let logs = Logs { log: log_beside(own.as_deref().unwrap_or(&settings.with_file_name("logs").join("tequila.log"))), said_here: own.is_none() };
    let run = Run { game: &game, series_s: false, stream_budget: None, card_budget: None, arguments: &[] };
    let native = Native { run: &run, title, beside: &beside, folder: &folder, logs: &logs, config: &config, threads, cvv };
    native.prepare_only()
}

fn resolve_game_exe(paths: &[PathBuf], fallback_dir: Option<&Path>) -> Result<PathBuf> {
    match paths.first() {
        Some(path) if path.is_file() => Ok(path.clone()),
        Some(path) => Ok(path.join(GAME)),
        None => Ok(fallback_dir.context("no game folder given and LARP_GAME_DIR is not set")?.join(GAME)),
    }
}

/// Starts the game's Windows program and stays until the game is over, or says why the classic version starts.
pub(crate) fn start(run: &Run) -> Start {
    // (The classic version begins anew by itself, and stays what it is.)
    let anew = std::env::var_os("LARP_RELAUNCHED_FROM").is_some();
    let came = if anew { Ok(Start::Classic) } else { choose(run) };
    match came {
        Ok(Start::Over(code)) => return Start::Over(code),
        Ok(Start::Classic) => {}
        Err(why) => println!("engine         native: not used: {why:#}"),
    }
    if !anew {
        println!("engine         classic");
    }
    // SAFETY: only this thread runs yet that reads or writes the environment.
    unsafe { std::env::set_var(ENGINE, "classic") };
    Start::Classic
}

fn choose(run: &Run) -> Result<Start> {
    let beside = std::env::current_exe()?.parent().context("the folder of tequila.exe")?.to_owned();
    let folder = beside.join("native");
    // (Also before a classic start: what goes on behind the last game would take the card and the processor from this one.)
    prepare::stop_later(&folder);
    let config = larp_core::Config::load()?;
    let title = run.game.parent().context("the game's folder")?;
    let settings = crate::translate::settings_path(&config, &[title.to_owned()]);
    let menu = settings.with_file_name("menu_style.ini");
    if chosen(std::env::var(ENGINE).ok().as_deref(), kept(&menu, "engine").as_deref()) == Engine::Classic {
        return Ok(Start::Classic);
    }
    if parts::PARTS.is_empty() && !folder.is_dir() {
        bail!("this tequila.exe does not carry it, and there is no {}", folder.display());
    }
    println!("engine         native");
    let asked = |variable: &str, file: &Path, key: &str| std::env::var(variable).ok().filter(|v| !v.trim().is_empty()).or_else(|| kept(file, key));
    let threads = threads(asked("LARP_PRELOAD_JOBS", &menu, "preload_workers").as_deref());
    let cvv = is_on(asked("LARP_CVV", &settings, "nvapi_cvv").as_deref());
    let own = std::env::var_os("LARP_LOG_FILE").map(PathBuf::from).filter(|log| log.is_absolute());
    let logs = Logs { log: log_beside(own.as_deref().unwrap_or(&settings.with_file_name("logs").join("tequila.log"))), said_here: own.is_none() };
    let start = Native { run, title, beside: &beside, folder: &folder, logs: &logs, config: &config, threads, cvv };
    match start.go() {
        // (Two games would write over each other's saves.)
        Err(why) if runs(&folder.join(PROGRAM)) => {
            println!("native         the game is running already ({why:#})");
            Ok(Start::Over(1))
        }
        came => came,
    }
}

/// The environment goes first, then what the menu keeps.
fn chosen(asked: Option<&str>, kept: Option<&str>) -> Engine {
    let of = |text: Option<&str>| match text?.trim().to_ascii_lowercase().as_str() {
        "native" => Some(Engine::Native),
        "classic" => Some(Engine::Classic),
        _ => None,
    };
    of(asked).or_else(|| of(kept)).unwrap_or(DEFAULT)
}

/// What a file of `key = value` lines says of a key. The last line counts, as for whoever else reads these files.
fn kept(file: &Path, key: &str) -> Option<String> {
    let text = std::fs::read(file).ok()?;
    let text = String::from_utf8_lossy(&text);
    let lines = text.trim_start_matches('\u{feff}').lines().filter_map(|line| line.split_once('='));
    lines.filter(|(k, _)| k.trim() == key).last().map(|(_, value)| value.trim().to_owned()).filter(|value| !value.is_empty())
}

/// The workers as the program that compiles takes them, for which 1 is all of the processor's threads but two.
fn threads(asked: Option<&str>) -> usize {
    match asked.and_then(|n| n.trim().parse::<usize>().ok()) {
        None | Some(0) => 1,
        Some(n) => n.max(2),
    }
}

fn is_on(said: Option<&str>) -> bool {
    said.is_some_and(|said| matches!(said.trim().to_ascii_lowercase().as_str(), "on" | "1" | "true" | "yes"))
}

/// Where the native program writes its log.
struct Logs {
    log: PathBuf,
    /// It goes on this process' own output as well. Not where that has a log file: whoever named it, as the launcher does, reads the one beside it.
    said_here: bool,
}

/// The native program's log for a start whose own is `log`. (The launcher's `native.rs` looks for it by this name.)
fn log_beside(log: &Path) -> PathBuf {
    log.with_file_name(format!("{}-native.log", log.file_stem().unwrap_or_default().to_string_lossy()))
}

struct Native<'a> {
    run: &'a Run<'a>,
    /// The game's folder.
    title: &'a Path,
    /// That of `tequila.exe`, and `native` in it.
    beside: &'a Path,
    folder: &'a Path,
    logs: &'a Logs,
    config: &'a larp_core::Config,
    threads: usize,
    cvv: bool,
}

impl Native<'_> {
    fn install_parts(&self) -> Result<()> {
        let (game, folder, config) = (self.run.game, self.folder, self.config);
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32");
        std::fs::create_dir_all(folder).with_context(|| format!("making {}", folder.display()))?;
        room_for(folder, PROGRAMS, "its programs")?;
        let written = parts::write(folder, parts::PARTS)?;
        if !written.is_empty() {
            println!("native         wrote {} to {}", written.join(", "), folder.display());
        }
        parts::runtime(folder, self.beside)?;
        let put = parts::cpp_runtime(folder, self.title, &system)?;
        if !put.is_empty() {
            println!("native         Windows lacks {}: the game's own go beside its program", put.join(", "));
        }
        make_list(folder, game, &list::lists_in(&config.cache_dir.join("pipelines")));
        Ok(())
    }

    fn prepare_only(&self) -> Result<()> {
        let (game, folder, config) = (self.run.game, self.folder, self.config);
        let program = folder.join(PROGRAM);
        if runs(&program) {
            bail!("the native game is still running; close it first");
        }
        let build = blake3::hash(&std::fs::read(game).with_context(|| format!("reading {}", game.display()))?).to_hex();
        if build.as_str() != BUILD {
            bail!("this is another version of the game than the native program is for (its BLAKE3 is {build})");
        }
        let card = card::ask(self.cvv)?;
        println!("native         {card}");
        let made_for = format!("{build} {}", card::kind(&card));
        let by = made_by(card::kind(&card));
        let source = making::Source { build: &made_for, by: &by };
        let logs = self.logs.log.parent().context("the log's folder")?;
        std::fs::create_dir_all(logs).with_context(|| format!("making {}", logs.display()))?;
        let log = Some(self.logs.log.with_file_name(format!("{}-pipelines.log", self.logs.log.file_stem().unwrap_or_default().to_string_lossy())));
        let job = prepare::Job { program: program.clone(), threads: self.threads, log, card, cache: config.cache_dir.clone() };
        self.install_parts()?;

        let mut steps = 0;
        let missing = making::missing(folder, &source, &making::STEPS);
        if !missing.is_empty() {
            making::can(folder, &source, &missing)?;
            let names = missing.iter().map(|step| step.file).collect::<Vec<_>>().join(", ");
            println!("native         made from the game's files now: {names}");
            let mut other = Command::new(std::env::current_exe()?);
            other.arg("native-make").args([game, folder]).args([source.build, source.by]);
            let more = usize::from(job.no_room().is_none());
            match window::show(other, &PREPARE_MAKING, (0, more)) {
                Outcome::Finished(Ok(ended)) if ended.success() => steps = missing.len(),
                Outcome::Finished(ended) => bail!("the files were not made: {}", failed(ended)),
                Outcome::PlayNow | Outcome::Quit => {
                    window::clear_embed();
                    return Ok(());
                }
            }
        }
        self.make_program(&program)?;

        if !job.is_done() {
            if !job.has_list() {
                println!("native         no list of the game's pipelines yet: those of compute are made now, the rest after your first session");
            }
            if let Some(why) = job.no_room() {
                bail!("pipelines cannot be prepared: {why}");
            }
            let mut other = job.command("native-prepare")?;
            self.around(&mut other);
            match window::show(other, &PREPARE_PIPELINES, (steps, 0)) {
                Outcome::Finished(Ok(ended)) if ended.success() => {}
                Outcome::Finished(ended) => bail!("not every pipeline was made: {}", failed(ended)),
                Outcome::PlayNow | Outcome::Quit => {
                    window::clear_embed();
                    return Ok(());
                }
            }
        } else if steps == 0 {
            println!("native         shaders and pipelines are already prepared");
        }
        window::clear_embed();
        Ok(())
    }

    fn go(&self) -> Result<Start> {
        let (game, folder, config) = (self.run.game, self.folder, self.config);
        let program = folder.join(PROGRAM);
        let build = blake3::hash(&std::fs::read(game).with_context(|| format!("reading {}", game.display()))?).to_hex();
        if build.as_str() != BUILD {
            bail!("this is another version of the game than the native program is for (its BLAKE3 is {build})");
        }
        let card = card::ask(self.cvv)?;
        println!("native         {card}");
        // (Its programs are made for one kind of card, and again when another is put in.)
        let made_for = format!("{build} {}", card::kind(&card));
        let by = made_by(card::kind(&card));
        let source = making::Source { build: &made_for, by: &by };
        let logs = self.logs.log.parent().context("the log's folder")?;
        std::fs::create_dir_all(logs).with_context(|| format!("making {}", logs.display()))?;
        let log = Some(self.logs.log.with_file_name(format!("{}-pipelines.log", self.logs.log.file_stem().unwrap_or_default().to_string_lossy())));
        let job = prepare::Job { program: program.clone(), threads: self.threads, log, card, cache: config.cache_dir.clone() };
        let mut steps = 0;
        if !runs(&program) {
            self.install_parts()?;
            match make(game, folder, &source, &job)? {
                Next::On(made) => steps = made,
                Next::Skip => {
                    window::clear_embed();
                    println!("{CHOSEN}");
                    return Ok(Start::Classic);
                }
                Next::Quit => {
                    window::clear_embed();
                    return Ok(Start::Over(0));
                }
            }
            self.make_program(&program)?;
        }
        // What is not compiled before play: whether it is made behind the game.
        let mut later = None;
        if !runs(&program) && !job.is_done() {
            // (Before a first session only what needs no list is made.)
            let first = !job.has_list();
            later = Some(first);
            if first {
                println!("native         no list of the game's pipelines yet: those of compute are made before play, the rest when the game is closed; this first session may stutter");
            }
            if let Some(why) = job.no_room() {
                println!("native         pipelines are not made before play: {why}");
            } else {
                let mut other = job.command("native-prepare")?;
                self.around(&mut other);
                match window::show(other, &PREPARING, (steps, 0)) {
                    Outcome::Finished(Ok(ended)) if ended.success() => later = first.then_some(true),
                    Outcome::Finished(ended) => println!("native         not every pipeline was made before play: {}", failed(ended)),
                    Outcome::PlayNow => later = Some(true),
                    Outcome::Quit => {
                        window::clear_embed();
                        return Ok(Start::Over(0));
                    }
                }
            }
        }
        self.play(&program, &job, later)
    }

    /// The game's Windows program, from the player's copy of the game.
    fn make_program(&self, program: &Path) -> Result<()> {
        use std::os::windows::process::CommandExt;
        let mut maker = Command::new(self.folder.join(parts::MAKER));
        maker.arg("pc-program").args([self.run.game, program]).arg(env!("TEQUILA_BUILD_ID"));
        let made = maker.stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW).output().context("making the game's Windows program")?;
        if !made.status.success() {
            bail!("the game's Windows program was not made: {} {}", made.status, String::from_utf8_lossy(&made.stderr).trim());
        }
        Ok(())
    }

    /// Where everything is, for whatever runs the game's program: the same folders as this process has, by whichever way it found them.
    fn around(&self, run: &mut Command) {
        run.current_dir(self.folder)
            .env("LARP_GAME_DIR", self.title)
            .env("LARP_DATA_DIR", &self.config.data_dir)
            .env("LARP_CACHE_DIR", &self.config.cache_dir);
        // (What the launcher names anyway; for a start without it.)
        let unset = |variable: &str| std::env::var_os(variable).is_none_or(|value| value.is_empty());
        for (variable, name) in [("LARP_DLSS_PATH", "dlss"), ("LARP_FSR_PATH", "fsr"), ("LARP_XESS_PATH", "xess"), ("LARP_STREAMLINE_DIR", "streamline")] {
            let models = self.beside.join(name);
            if unset(variable) && models.is_dir() {
                run.env(variable, models);
            }
        }
        // One file of keys for both engines: the one beside `tequila.exe`, where there is one.
        let keys = self.beside.join("bindings.ini");
        if unset("LARP_MNK_BINDINGS") && keys.is_file() {
            run.env("LARP_MNK_BINDINGS", keys);
        }
        rr::forward(run, unset("LARP_DLSS_RR_PRESET"), std::env::var("LARP_RR_PRESET").ok().as_deref());
        // What `tequila run` takes on its command line, where the environment says nothing. (Series X is what the program takes for itself.)
        let given = [
            ("LARP_CONSOLE", self.run.series_s.then(|| "series-s".to_owned())),
            ("LARP_STREAM_BUDGET_MB", self.run.stream_budget.map(|mb| mb.to_string())),
            ("LARP_CARD_BUDGET_MB", self.run.card_budget.map(|mb| mb.to_string())),
        ];
        for (variable, value) in given {
            if let Some(value) = value.filter(|_| unset(variable)) {
                run.env(variable, value);
            }
        }
    }

    fn play(&self, program: &Path, job: &prepare::Job, later: Option<bool>) -> Result<Start> {
        let mut run = Command::new(program);
        self.around(&mut run);
        // (What it was started by is settled. Left there, its menu could not choose another one for the next start.)
        run.args(self.run.arguments).env_remove(ENGINE);
        if later.is_some() && std::env::var_os("LARP_PC_RENDER_PREPARE").is_none() {
            // (It would open the same window once more.)
            run.env("LARP_PC_RENDER_PREPARE", "0");
        }
        let log = self.logs.log.clone();
        forget_logs(&log);
        run.env("LARP_LOG_FILE", &log).stdin(Stdio::null());
        if !self.logs.said_here {
            run.stdout(Stdio::null()).stderr(Stdio::null());
        }
        let tether = follow::Tether::new()?;
        tether.tie(&mut run);
        let mut running = run.spawn().with_context(|| format!("starting {}", program.display()))?;
        println!("native         {} (its log: {})", program.display(), log.display());
        let code = match watch(&mut running, &log)? {
            Watched::Runs => tether.follow(running, program)?,
            Watched::Over => 0,
        };
        if tether.wants_classic() {
            window::clear_embed();
            println!("{CHOSEN}");
            return Ok(Start::Classic);
        }
        if later == Some(true) {
            let mut other = job.command("native-later")?;
            self.around(&mut other);
            follow::keep_our_output();
            match prepare::alone(&mut other).spawn() {
                Ok(_) => println!("native         pipelines go on being made now that the game is closed"),
                Err(e) => println!("native         the pipelines are left to the next start: {e}"),
            }
        }
        println!("title exited with {code}");
        Ok(Start::Over(code))
    }
}

/// The logs of the last session's further starts (`x-again2.log`) go with the first one's, which this session writes anew.
fn forget_logs(log: &Path) {
    let first = format!("{}-again", log.file_stem().unwrap_or_default().to_string_lossy());
    for old in log.parent().and_then(|logs| std::fs::read_dir(logs).ok()).into_iter().flatten().flatten() {
        let name = old.file_name();
        let number = name.to_str().and_then(|name| name.strip_prefix(&*first)?.strip_suffix(".log"));
        if number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
            let _ = std::fs::remove_file(old.path());
        }
    }
}

enum Watched {
    /// It has begun.
    Runs,
    /// It ended in good order before: another one runs already, and is in front now.
    Over,
}

/// Waits until the game has begun. `Err`: it ended before.
fn watch(game: &mut std::process::Child, log: &Path) -> Result<Watched> {
    let started = Instant::now();
    let mut begun = None::<Instant>;
    while begun.map_or(started.elapsed() < START, |begun| begun.elapsed() < WATCHED) {
        if let Some(ended) = game.try_wait()? {
            if ended.success() {
                // (One that has begun may have begun anew already.)
                return Ok(if begun.is_some() || has_begun(log) { Watched::Runs } else { Watched::Over });
            }
            let why = std::fs::read_to_string(log).ok().and_then(|log| cannot(&log)).unwrap_or_else(|| ended.to_string());
            bail!("the game ended while starting: {why} (its log: {})", log.display());
        }
        if begun.is_none() && has_begun(log) {
            begun = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(Watched::Runs)
}

fn has_begun(log: &Path) -> bool {
    std::fs::read_to_string(log).is_ok_and(|text| text.contains(BEGINS))
}

/// Why the program's log says that the game cannot start.
fn cannot(log: &str) -> Option<String> {
    log.lines().rev().find_map(|line| Some(line.split_once("the game cannot start: ")?.1.trim().to_owned()))
}

/// Whether to go on with the native start.
enum Next {
    /// So many files were made for it now.
    On(usize),
    Skip,
    Quit,
}

/// The list of pipelines this program carries, if it was built with one.
fn given_list() -> Result<Option<Vec<u8>>> {
    parts::GIVEN.as_ref().map(|given| given.bytes()).transpose()
}

/// Has the list of pipelines made from the one this program carries and those of earlier runs. (That it cannot be is no reason for anything: the program
/// does without.)
fn make_list(folder: &Path, game: &Path, from: &[PathBuf]) {
    match making::list(folder, game, from, parts::GIVEN.as_ref()) {
        Ok(None) => {}
        Ok(Some(what)) => println!("native         made {}: {what}", making::LIST),
        Err(why) => println!("native         no list of pipelines: {why:#}"),
    }
}

/// Has the files made that are missing or of another version, in a process of its own, with the window. Those of an earlier Tequila are used where the
/// new ones cannot be made, or the player does not want to wait for them.
fn make(game: &Path, folder: &Path, source: &making::Source, job: &prepare::Job) -> Result<Next> {
    let missing = making::missing(folder, source, &making::STEPS);
    if missing.is_empty() {
        return Ok(Next::On(0));
    }
    let will_do = making::will_do(folder, source, &making::STEPS);
    let names = missing.iter().map(|step| step.file).collect::<Vec<_>>().join(", ");
    if let Err(why) = making::can(folder, source, &missing) {
        if !will_do {
            return Err(why);
        }
        println!("native         {names}: that of an earlier Tequila stays in use: {why:#}");
        return Ok(Next::On(0));
    }
    println!("native         made from the game's files now{}: {names}", if will_do { ", for it is of an earlier Tequila" } else { "" });
    let mut other = Command::new(std::env::current_exe()?);
    other.arg("native-make").args([game, folder]).args([source.build, source.by]);
    let look = if will_do {
        &UPDATING
    } else if job.has_list() {
        &MAKING
    } else {
        &MAKING_FIRST
    };
    // (The pipelines come behind it: they are of the new files.)
    Ok(match window::show(other, look, (0, usize::from(job.no_room().is_none()))) {
        Outcome::Finished(Ok(ended)) if ended.success() => Next::On(missing.len()),
        Outcome::Finished(ended) if will_do => {
            println!("native         {names}: that of an earlier Tequila stays in use: {}", failed(ended));
            Next::On(0)
        }
        Outcome::Finished(ended) => bail!("the files were not made: {}", failed(ended)),
        Outcome::PlayNow if will_do => Next::On(0),
        Outcome::PlayNow => Next::Skip,
        Outcome::Quit => Next::Quit,
    })
}

/// The maker of the game's files that this program carries, for [`making::Source`], in a process of its own ([`programs::by`]). Empty where it does not
/// say: then no file is made again for its sake.
fn made_by(card: &str) -> String {
    use std::os::windows::process::CommandExt;
    if !cfg!(feature = "native-pack") {
        return String::new();
    }
    let said = std::env::current_exe().and_then(|own| {
        Command::new(own).args(["native-by", card]).env_remove("LARP_LOG_FILE").stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW).output()
    });
    said.ok().and_then(|said| read_by(&String::from_utf8_lossy(&said.stdout))).unwrap_or_default()
}

const MADE_BY: &str = "made by: ";

fn read_by(said: &str) -> Option<String> {
    let by = said.lines().find_map(|line| line.strip_prefix(MADE_BY))?.trim();
    (by.len() == 16 && by.bytes().all(|b| b.is_ascii_hexdigit())).then(|| by.to_owned())
}

/// Why the work the window showed last is not done.
fn failed(ended: std::io::Result<std::process::ExitStatus>) -> String {
    window::why().unwrap_or_else(|| ended.map_or_else(|e| e.to_string(), |ended| ended.to_string()))
}

/// Whether the program is running: Windows lets nobody write a file that is.
fn runs(program: &Path) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    std::fs::OpenOptions::new().write(true).open(program).is_err_and(|e| e.raw_os_error() == Some(SHARING_VIOLATION))
}

/// What a start has done in a process of its own (`tequila native-...`, not for players): its exit code. `None`: this process is something else.
pub(crate) fn helper() -> Option<i32> {
    let mut given = std::env::args_os().skip(1);
    let what = given.next()?;
    let what = what.to_str().filter(|what| what.starts_with("native-"))?.to_owned();
    let given: Vec<PathBuf> = given.map(PathBuf::from).collect();
    larp_core::logging::init();
    let came = match (&*what, &given[..]) {
        ("native-card", []) => {
            println!("{}", card::look());
            Ok(0)
        }
        #[cfg(feature = "native-pack")]
        ("native-by", [card]) => programs::by(&card.to_string_lossy()).map(|by| {
            println!("{MADE_BY}{by}");
            0
        }),
        ("native-make", [game, folder, build, by]) => {
            let source = making::Source { build: &build.to_string_lossy(), by: &by.to_string_lossy() };
            making::all(game, folder, &source, &making::STEPS).map(|()| 0)
        }
        ("native-prepare", job) => prepare::Job::read(job).and_then(|job| job.before_play()),
        ("native-later", job) => prepare::Job::read(job).and_then(|job| job.behind_the_game()),
        _ => return None,
    };
    let code = came.unwrap_or_else(|why| {
        println!("{}{why:#}", window::FAILED);
        1
    });
    larp_core::logging::flush();
    Some(code)
}

/// The command line of this start. Usually its own; but the native program, asked by the player for the classic version, starts `tequila.exe` with
/// nothing but the game's own arguments (`native/`'s `system::ending`). `None`: a start that still waits for that game takes it from here.
pub(crate) fn arguments() -> Option<Vec<OsString>> {
    let own: Vec<OsString> = std::env::args_os().collect();
    if std::env::var_os(follow::CLASSIC).is_none() {
        return Some(own);
    }
    // SAFETY: the process' first thread, before any other.
    unsafe { std::env::remove_var(follow::CLASSIC) };
    if follow::somebody_waits() {
        return None;
    }
    let game = PathBuf::from(std::env::var_os("LARP_GAME_DIR").unwrap_or_default()).join(GAME);
    Some(classic_arguments(own, game))
}

fn classic_arguments(own: Vec<OsString>, game: PathBuf) -> Vec<OsString> {
    let mut own = own.into_iter();
    let program = own.next().unwrap_or_else(|| PROGRAM.into());
    [program, "run".into(), game.into(), "--execute".into(), "--".into()].into_iter().chain(own).collect()
}

/// Whole or not at all: under another name first, then in the place of what is there.
fn put(to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(format!(".{}.part", std::process::id()));
    std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, to)).inspect_err(|_| {
        let _ = std::fs::remove_file(&part);
    })
}

/// The bytes free for this user on the disk of a folder that is there.
fn free(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    let mut bytes = 0;
    // SAFETY: a path with its end, and a number to write to; the other two are not asked for.
    let known = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(wide.as_ptr(), &mut bytes, std::ptr::null_mut(), std::ptr::null_mut())
    };
    (known != 0).then_some(bytes)
}

/// What is left alone of a disk: it is the saves', and the native program leaves as much (`stays` in its `system/saves.rs`). `asked`:
/// `LARP_KEEP_MIN_FREE_MB`, which counts from 2048 on.
fn spare(asked: Option<&str>) -> u64 {
    let asked = asked.and_then(|v| v.trim().parse::<u64>().ok()).and_then(|mb| mb.checked_mul(1 << 20));
    asked.filter(|&bytes| bytes >= 2 << 30).unwrap_or(SPARE)
}

/// Whether so many bytes can be written there, with [`spare`] left. (Where Windows does not say, the writing will.)
fn room_for(folder: &Path, bytes: u64, what: &str) -> Result<()> {
    let needs = bytes.saturating_add(spare(std::env::var("LARP_KEEP_MIN_FREE_MB").ok().as_deref()));
    match free(folder) {
        Some(free) if free < needs => {
            bail!("making {what} needs {} free on the disk of {}, and {} are", gigabytes(needs), folder.display(), gigabytes(free))
        }
        _ => Ok(()),
    }
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of a test's own, gone with it.
    pub(super) struct Scratch(pub(super) PathBuf);

    impl Scratch {
        pub(super) fn new(name: &str) -> Scratch {
            let at = std::env::temp_dir().join(format!("tequila-native-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            std::fs::create_dir_all(&at).unwrap();
            Scratch(at)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_environment_goes_before_the_menu_and_the_default_comes_last() {
        use Engine::*;
        assert_eq!(chosen(None, None), DEFAULT);
        assert_eq!(chosen(Some("auto"), None), DEFAULT);
        assert_eq!([chosen(Some("auto"), Some("native")), chosen(Some(""), Some("classic"))], [Native, Classic]);
        assert_eq!([chosen(Some("native"), Some("classic")), chosen(Some(" Classic "), Some("native"))], [Native, Classic]);
        assert_eq!([chosen(Some("what"), Some("classic")), chosen(None, Some("NATIVE"))], [Classic, Native]);
    }

    #[test]
    fn a_key_is_read_as_the_menu_writes_it() {
        let at = Scratch::new("kept");
        let file = at.0.join("menu_style.ini");
        assert_eq!(kept(&file, "engine"), None);
        std::fs::write(&file, "\u{feff}engine = classic\r\nengines = x\r\nempty =\r\nengine=native\r\n").unwrap();
        assert_eq!((kept(&file, "engine").as_deref(), kept(&file, "empty"), kept(&file, "none")), (Some("native"), None, None));
    }

    #[test]
    fn one_worker_is_not_taken_for_all_of_them() {
        assert_eq!([None, Some(""), Some("0"), Some("1"), Some("8")].map(threads), [1, 1, 1, 2, 8]);
        assert_eq!([None, Some("default"), Some("off"), Some("On"), Some("1")].map(is_on), [false, false, false, true, true]);
    }

    #[test]
    fn the_games_program_gets_the_folders_and_what_the_command_line_said() {
        let at = Scratch::new("around");
        std::fs::create_dir_all(at.0.join("dlss")).unwrap();
        let config = larp_core::Config { game_dir: None, cache_dir: at.0.join("cache"), data_dir: at.0.join("data") };
        let run = Run { game: &at.0.join("game").join(GAME), series_s: true, stream_budget: Some(3000), card_budget: None, arguments: &[] };
        let (title, folder) = (at.0.join("game"), at.0.join("native"));
        let logs = Logs { log: log_beside(&at.0.join("tequila.log")), said_here: false };
        assert_eq!(logs.log, at.0.join("tequila-native.log"));
        let native = Native { run: &run, title: &title, beside: &at.0, folder: &folder, logs: &logs, config: &config, threads: 1, cvv: false };
        let mut command = Command::new("x");
        native.around(&mut command);
        let of = |name: &str| command.get_envs().find(|(k, _)| *k == name).and_then(|(_, v)| Some(PathBuf::from(v?)));
        assert_eq!((of("LARP_GAME_DIR"), of("LARP_DATA_DIR"), of("LARP_CACHE_DIR")), (Some(title.clone()), Some(at.0.join("data")), Some(at.0.join("cache"))));
        assert_eq!(command.get_current_dir(), Some(&*folder));
        if ["LARP_DLSS_PATH", "LARP_FSR_PATH", "LARP_CONSOLE", "LARP_STREAM_BUDGET_MB"].iter().all(|name| std::env::var_os(name).is_none()) {
            assert_eq!((of("LARP_DLSS_PATH"), of("LARP_FSR_PATH")), (Some(at.0.join("dlss")), None));
            assert_eq!((of("LARP_CONSOLE"), of("LARP_STREAM_BUDGET_MB"), of("LARP_CARD_BUDGET_MB")), (Some("series-s".into()), Some("3000".into()), None));
        }
    }

    #[test]
    fn the_maker_is_one_word_or_nothing() {
        assert_eq!(read_by("INFO something\r\nmade by: 0123456789abcdef\r\n").as_deref(), Some("0123456789abcdef"));
        assert_eq!([read_by(""), read_by("made by: \n"), read_by("made by: 0123 56789abcdef")], [None, None, None]);
        #[cfg(feature = "native-pack")]
        {
            let [one, other] = ["nvidia-32", "amd-64"].map(|card| programs::by(card).unwrap());
            assert_eq!(read_by(&format!("{MADE_BY}{one}")).as_ref(), Some(&one));
            assert!(one != other && one == programs::by("nvidia-32").unwrap() && programs::by("").is_err());
        }
    }

    #[test]
    fn a_classic_start_asked_for_in_the_game_is_a_run() {
        let own = ["tequila.exe", "-skipToIIS"].map(OsString::from).to_vec();
        assert_eq!(classic_arguments(own, "g.exe".into()), ["tequila.exe", "run", "g.exe", "--execute", "--", "-skipToIIS"].map(OsString::from));
    }

    #[test]
    fn a_program_runs_only_while_it_does() {
        let at = Scratch::new("runs");
        let program = at.0.join("wait.exe");
        assert!(!runs(&program));
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/ping.exe");
        std::fs::copy(system, &program).unwrap();
        assert!(!runs(&program));
        let mut child = Command::new(&program).args(["-n", "30", "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap();
        assert!(runs(&program));
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn a_game_that_ends_while_starting_says_why() {
        let at = Scratch::new("watch");
        let log = at.0.join("game.log");
        std::fs::write(&log, "INFO one\nERROR tequila_pc::start: the game cannot start: there is no card\nINFO gone\n").unwrap();
        let ends = |code: &str| Command::new("cmd").args(["/c", "exit", code]).spawn().unwrap();
        let why = watch(&mut ends("1"), &log).map(|_| ()).unwrap_err().to_string();
        assert!(why.starts_with("the game ended while starting: there is no card (its log: "), "{why}");
        assert!(matches!(watch(&mut ends("0"), &log).unwrap(), Watched::Over));
        assert!(watch(&mut ends("3"), &at.0.join("none.log")).map(|_| ()).unwrap_err().to_string().contains('3'));
        std::fs::write(&log, format!("INFO {BEGINS}\n")).unwrap();
        assert!(matches!(watch(&mut ends("0"), &log).unwrap(), Watched::Runs));
    }

    #[test]
    fn logs_of_further_starts_do_not_pile_up() {
        let at = Scratch::new("logs");
        for name in ["n.log", "n-again2.log", "n-again13.log", "n-again.log", "n-againx.log", "other-again2.log"] {
            std::fs::write(at.0.join(name), b"").unwrap();
        }
        forget_logs(&at.0.join("n.log"));
        let mut left: Vec<_> = std::fs::read_dir(&at.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        assert_eq!(left, ["n-again.log", "n-againx.log", "n.log", "other-again2.log"]);
    }
}
