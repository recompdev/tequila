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
mod optiscaler;
mod parts;
mod prepare;
#[cfg(feature = "native-pack")]
mod programs;
#[cfg(feature = "native-pack")]
mod modpacks;
mod rr;
mod saves;
mod window;

mod preflight {
    //! Whether a card of this PC can draw what the native program asks of it, before anything is made for it: the same questions as the program's own
    //! (`native/`'s `render/card.rs`), asked in a process of its own (`tequila native-card`), so that the classic start has no device of ours in it and a
    //! driver that fails here ends nobody else. From Darner's `native/card.rs` (GPL-3.0-or-later).

    use super::card::{self, NVIDIA};
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result, bail};
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::core::Interface;

    const CAN: &str = "card: ";
    const CANNOT: &str = "no card: ";
    const PATIENCE: Duration = Duration::from_secs(30);

    /// The card the native program would take, with its driver's version. `Err`: there is none, and what each lacks.
    pub(super) fn ask(options: card::Options) -> Result<Selected> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut other = Command::new(std::env::current_exe()?);
        other.arg("native-card").env("LARP_CVV", if options.cvv || card::driver_allowed(std::env::var("LARP_CVV").ok().as_deref()) { "1" } else { "0" }).env_remove("LARP_LOG_FILE").env_remove(card::ADAPTER_LUID)
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW);
        if let Some(n) = options.adapter {
            other.env("LARP_ADAPTER", format!("#{n}"));
        } else {
            other.env_remove("LARP_ADAPTER");
        }
        let mut other = other.spawn().context("asking the graphics card")?;
        let began = Instant::now();
        let ended = loop {
            if let Some(ended) = other.try_wait()? {
                break ended;
            }
            if began.elapsed() > PATIENCE {
                let _ = other.kill();
                let _ = other.wait();
                bail!("the graphics card did not say what it can do within {} s", PATIENCE.as_secs());
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let mut said = String::new();
        other.stdout.take().context("what the card said")?.read_to_string(&mut said)?;
        read(&said).unwrap_or_else(|| bail!("the graphics card could not be asked ({ended})"))
    }

    /// What the answer ends with: the kind of card its programs are made for (`larp_pack::Card`, in one word).
    const KIND: &str = ", programs for ";

    /// The kind of card in what [`ask`] says.
    pub(super) fn kind(card: &str) -> &str {
        card.rsplit_once(KIND).map_or("", |c| c.1)
    }

    /// The kind of a card, as `larp_pack::Card` reads and writes it: its maker, the most lanes of a wave it runs, and what else the translator asks of a
    /// card (`larp-gpu`'s `host.rs` tells it the same for the classic renderer).
    fn kind_of(said: &DXGI_ADAPTER_DESC1, name: &str, device: &ID3D12Device, traces: bool) -> String {
        let mut waves = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
        // SAFETY: a structure of the size the query writes. Where the device does not know it, it stays at nought.
        let known = unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS1, (&raw mut waves).cast(), size_of_val(&waves) as u32) }.is_ok();
        let mut small = D3D12_FEATURE_DATA_D3D12_OPTIONS4::default();
        // SAFETY: as above.
        let _ = unsafe { device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS4, (&raw mut small).cast(), size_of_val(&small) as u32) };
        let (nvidia, amd) = (said.VendorId == NVIDIA, said.VendorId == 0x1002);
        let maker = if nvidia { "nvidia" } else if amd { "amd" } else { "other" };
        let mut kind = format!("{maker}-{}", if known { waves.WaveLaneCountMax } else { 32 });
        let also = [
            (small.Native16BitShaderOpsSupported.as_bool(), "+half"),
            (larp_gpu::is_blackwell_adapter(nvidia, name), "+blackwell"),
            (amd && larp_shader::emit::rdna2_device(said.DeviceId), "+rdna2"),
            (said.VendorId == 0x1002 && matches!(said.DeviceId, 0x7550 | 0x7590), "+rx9000"),
            (larp_gpu::on_wine(), "+wine"),
            // Darner f45d664 (GPL-3.0-or-later). Keep existing DXR pack identities.
            (!traces, "+without-rays"),
        ];
        also.iter().filter(|(is, _)| *is).for_each(|(_, word)| kind += word);
        kind
    }

    /// Keep the boot-local identity and upload path out of the persistent preparation stamp.
    #[derive(Debug)]
    pub(super) struct Selected {
        pub(super) luid: u64,
        pub(super) description: String,
        pub(super) upload: String,
    }

    fn read(said: &str) -> Option<Result<Selected>> {
        let parse = |card: &str| {
            let mut parts = card.splitn(3, '\t');
            let id = parts.next().context("missing adapter LUID")?;
            Ok(Selected {
                luid: card::parse_luid(id).map_err(anyhow::Error::msg)?,
                upload: parts.next().context("missing upload path")?.to_owned(),
                description: parts.next().context("missing card description")?.to_owned(),
            })
        };
        said.lines().find_map(|line| {
            let can = line.strip_prefix(CAN).map(parse);
            can.or_else(|| line.strip_prefix(CANNOT).map(|why| Err(anyhow::anyhow!("{}", why.trim()))))
        })
    }

    pub(super) fn look() -> String {
        match find() {
            Ok(card) => format!("{CAN}{:016x}\t{}\t{}", card.luid, card.upload, card.description),
            Err(why) => format!("{CANNOT}{why}"),
        }
    }

    fn find() -> Result<Selected, String> {
        let mut refused = Vec::new();
        card::ask_windows();
        let options = card::options("", std::env::var("LARP_CVV").ok().as_deref(), std::env::var("LARP_ADAPTER").ok().as_deref());
        for (adapter, said) in card::in_turn(options.adapter)? {
            let name = card::name_of(&said);
            let luid = card::luid(said.AdapterLuid);
            let mut device: Option<ID3D12Device> = None;
            // SAFETY: a live hardware adapter and room for one device.
            let made = unsafe { D3D12CreateDevice(&adapter, D3D_FEATURE_LEVEL_12_0, &mut device) };
            let Some(device) = made.ok().and(device) else {
                refused.push(format!("{name} (LUID {luid:016x}) makes no Direct3D 12 device"));
                continue;
            };
            let (can, upload) = match card::check(&device, &said, options.cvv) {
                Ok(found) => found,
                Err(why) => {
                    refused.push(format!("{name} (LUID {luid:016x}) {why}"));
                    continue;
                }
            };
            // SAFETY: a plain query on the same adapter.
            let driver = unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }.unwrap_or(0) as u64;
            let version: Vec<_> = (0..4).rev().map(|i| (driver >> (16 * i) & 0xffff).to_string()).collect();
            let description = format!("{name}, driver {}{KIND}{}", version.join("."), kind_of(&said, &name, &device, can.traces()));
            return Ok(Selected { luid, description, upload: upload.description() });
        }
        Err(if refused.is_empty() { "this PC has no graphics card".into() } else { refused.join("; ") })
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_answer_comes_through_among_other_lines() {
            let selected = read("D3D12 runtime: x\ncard: fedcba9800000012\tWindows GPU_UPLOAD\tCard 1, driver 32.0, programs for amd-64\r\n").unwrap().unwrap();
            assert_eq!(selected.luid, 0xfedc_ba98_0000_0012);
            assert_eq!(selected.description, "Card 1, driver 32.0, programs for amd-64");
            assert_eq!(kind(&selected.description), "amd-64");
            assert!(read("card: 2\tx\tGPU").unwrap().is_err());
            assert!(read("card: 0011223344556677").unwrap().is_err());
            assert_eq!(read("no card: Card 1 lacks mesh shaders\n").unwrap().unwrap_err().to_string(), "Card 1 lacks mesh shaders");
            assert!(read("").is_none());
            assert_eq!((kind("Card 1, driver 32.0, programs for amd-64"), kind("Card 1")), ("amd-64", ""));
            // (Whatever this PC has: an answer, not a crash.)
            assert!(read(&look()).is_some());
            #[cfg(feature = "native-pack")]
            for kind in ["nvidia-32+half", "nvidia-32+half+without-rays", "amd-64+half+rdna2", "other-16"] {
                assert_eq!(kind.parse::<larp_pack::Card>().unwrap().to_string(), kind);
            }
        }
    }
}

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

/// Puts Microsoft's Direct3D runtime beside `tequila.exe` where it is missing ([`parts::own_runtime`]). What goes wrong is said, and Windows decides.
pub(crate) fn own_runtime() {
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_owned));
    match beside.as_deref().map(parts::own_runtime) {
        Some(Ok(true)) => tracing::info!("Direct3D: D3D12\\D3D12Core.dll was missing beside tequila.exe, or another version, and is there now"),
        Some(Err(why)) => tracing::warn!("Direct3D: D3D12\\D3D12Core.dll beside tequila.exe: {why:#}"),
        _ => {}
    }
}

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

// Native preparation from Ememas07/tequila (GPL-3.0-or-later). Share the preflight,
// adapter identity, build checks and pipeline job with Play, but never start a game.
#[derive(Clone, Copy)]
enum Action {
    Play,
    Prepare(Option<usize>),
}

pub(crate) fn prepare_shaders(paths: &[PathBuf], jobs: Option<usize>) -> Result<()> {
    let config = larp_core::Config::load()?;
    let game = resolve_game_exe(paths, config.game_dir.as_deref())?;
    let run = Run { game: &game, series_s: false, stream_budget: None, card_budget: None, arguments: &[] };
    let result = choose(&run, &config, Action::Prepare(jobs));
    window::clear_embed();
    match result? {
        Start::Over(0) => Ok(()),
        _ => bail!("native shader preparation did not finish"),
    }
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
    let came = if anew { Ok(Start::Classic) } else { larp_core::Config::load().and_then(|config| choose(run, &config, Action::Play)) };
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

fn choose(run: &Run, config: &larp_core::Config, action: Action) -> Result<Start> {
    let beside = std::env::current_exe()?.parent().context("the folder of tequila.exe")?.to_owned();
    let folder = beside.join("native");
    // (Also before a classic start: what goes on behind the last game would take the card and the processor from this one.)
    prepare::stop_later(&folder);
    let title = run.game.parent().context("the game's folder")?;
    let settings = crate::translate::settings_path(config, &[title.to_owned()]);
    let menu = settings.with_file_name("menu_style.ini");
    let standalone = matches!(action, Action::Prepare(_));
    if !standalone && chosen(std::env::var(ENGINE).ok().as_deref(), kept(&menu, "engine").as_deref()) == Engine::Classic {
        return Ok(Start::Classic);
    }
    if parts::PARTS.is_empty() && !folder.is_dir() {
        bail!("this tequila.exe does not carry it, and there is no {}", folder.display());
    }
    println!("engine         native");
    let asked = |variable: &str, file: &Path, key: &str| std::env::var(variable).ok().filter(|v| !v.trim().is_empty()).or_else(|| kept(file, key));
    let threads = match action {
        Action::Prepare(Some(n)) if n > 0 => n.max(2),
        _ => threads(asked("LARP_PRELOAD_JOBS", &menu, "preload_workers").as_deref()),
    };
    let options = card::options(&settings_text(&settings), std::env::var("LARP_CVV").ok().as_deref(), std::env::var("LARP_ADAPTER").ok().as_deref());
    let own = std::env::var_os("LARP_LOG_FILE").map(PathBuf::from).filter(|log| log.is_absolute());
    let logs = Logs { log: log_beside(own.as_deref().unwrap_or(&settings.with_file_name("logs").join("tequila.log"))), said_here: own.is_none() };
    let start = Native { run, title, beside: &beside, folder: &folder, logs: &logs, config, threads, options };
    match start.go(standalone) {
        // (Two games would write over each other's saves.)
        Err(why) if !standalone && runs(&folder.join(PROGRAM)) => {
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

fn settings_text(path: &Path) -> String {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return String::new(),
        Err(e) => {
            tracing::warn!("could not read {}: {e}", path.display());
            return String::new();
        }
    };
    let wide = |read: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].as_chunks().0.iter().map(|&pair| read(pair)).collect::<Vec<_>>());
    match bytes[..] {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(&bytes).into_owned(),
    }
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
    options: card::Options,
}

// The standalone FasterMP host looks for the original game file in the
// command line or LARP_GAME_EXE. Native's own exe is a different file.
// Follow the loader's first-copy-wins order, including its working directory.
fn configure_fastermp(
    child: &mut Command,
    game: &Path,
    root: &Path,
    native: &Path,
    log: &Path,
    named: Option<PathBuf>,
    disabled: bool,
) -> std::io::Result<()> {
    child.env_remove("TEQUILA_FMP_PAIR");
    if disabled {
        return Ok(());
    }
    let extra = named.filter(|p| !p.as_os_str().is_empty()).map(|p| native.join(p));
    let dirs: Vec<_> = extra.into_iter().chain([root.join("mods"), native.join("mods")]).collect();
    if dirs.iter().any(|d| larp_modman::is_all_off(d)) {
        return Ok(());
    }
    let first = |file: &str| dirs.iter().find(|dir| dir.join(file).is_file());
    match (first("sixm_host.dll"), first("sixm.dll")) {
        (None, None) => {}
        (Some(host), Some(client)) if host == client => {
            let folder = std::path::absolute(host)?;
            child.env("LARP_GAME_EXE", std::path::absolute(game)?)
                .env("LARP_MODS", &folder)
                .env("TEQUILA_FMP_PAIR", &folder)
                .env("SIXM_CLIENT_DLL", folder.join("sixm.dll"))
                .env("SIXM_HOST_LOG", std::path::absolute(log)?.with_file_name("sixm-host.log"));
            println!("native         FasterMP: passing original game path and mods folder to Native");
        }
        _ => println!("native         FasterMP: put sixm_host.dll and sixm.dll together in one active mods folder; check for older copies"),
    }
    Ok(())
}

impl Native<'_> {
    fn go(&self, standalone: bool) -> Result<Start> {
        let (game, folder, config) = (self.run.game, self.folder, self.config);
        let program = folder.join(PROGRAM);
        let build = blake3::hash(&std::fs::read(game).with_context(|| format!("reading {}", game.display()))?).to_hex();
        if build.as_str() != BUILD {
            bail!("this is another version of the game than the native program is for (its BLAKE3 is {build})");
        }
        let preflight::Selected { luid, description: card, upload } = preflight::ask(self.options)?;
        println!("native         {card}, LUID {luid:016x}, {upload}");
        // (Its programs are made for one kind of card, and again when another is put in.)
        let made_for = format!("{build} {}", preflight::kind(&card));
        let by = made_by(preflight::kind(&card));
        let source = making::Source { build: &made_for, by: &by };
        let logs = self.logs.log.parent().context("the log's folder")?;
        std::fs::create_dir_all(logs).with_context(|| format!("making {}", logs.display()))?;
        let log = Some(self.logs.log.with_file_name(format!("{}-pipelines.log", self.logs.log.file_stem().unwrap_or_default().to_string_lossy())));
        let job = prepare::Job { program: program.clone(), threads: self.threads, log, card, cache: config.cache_dir.clone() };
        let mut steps = 0;
        let game_running = || -> Result<bool> {
            let running = runs(&program);
            if standalone && running {
                bail!("the native game is running, close it before preparing shaders");
            }
            Ok(running)
        };
        if !game_running()? {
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
            match make(game, folder, &source, &job, standalone)? {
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
        if !game_running()? && !job.is_done() {
            // (Before a first session only what needs no list is made.)
            let first = !job.has_list();
            later = Some(first);
            if first && standalone {
                println!("native         preparing compute pipelines now. Further pipelines become available after the first session.");
            } else if first {
                println!("native         no list of the game's pipelines yet: those of compute are made before play, the rest when the game is closed; this first session may stutter");
            }
            if let Some(why) = job.no_room() {
                if standalone {
                    bail!("pipelines cannot be prepared: {why}");
                }
                println!("native         pipelines are not made before play: {why}");
            } else {
                let mut other = job.command("native-prepare")?;
                self.around(&mut other, luid);
                let look = if standalone { &PREPARE_PIPELINES } else { &PREPARING };
                match window::show(other, look, (steps, 0)) {
                    Outcome::Finished(Ok(ended)) if ended.success() => later = first.then_some(true),
                    Outcome::Finished(ended) if standalone => bail!("not every pipeline was made: {}", failed(ended)),
                    Outcome::Finished(ended) => println!("native         not every pipeline was made before play: {}", failed(ended)),
                    Outcome::PlayNow => later = Some(true),
                    Outcome::Quit => {
                        window::clear_embed();
                        return Ok(Start::Over(0));
                    }
                }
            }
        }
        #[cfg(feature = "native-pack")]
        let overlays=modpacks::prepare(self.beside,folder,preflight::kind(&job.card));
        #[cfg(not(feature = "native-pack"))]
        let overlays=String::new();
        if standalone {
            println!("native         shader preparation finished");
            return Ok(Start::Over(0));
        }
        self.play(&program, &job, later, luid, &overlays)
    }

    /// The game's Windows program, from the player's copy of the game.
    fn make_program(&self, program: &Path) -> Result<()> {
        use std::os::windows::process::CommandExt;
        let name = program_name(program, env!("TEQUILA_BUILD_ID"));
        let mut maker = Command::new(self.folder.join(parts::MAKER));
        configure_fastermp(
            &mut maker, self.run.game, self.beside, self.folder, &self.logs.log,
            std::env::var_os("LARP_MODS_DIR").map(PathBuf::from), larp_modman::env_off(),
        )?;
        maker.arg("pc-program").args([self.run.game, program]).arg(&name);
        let made = maker.stdin(Stdio::null()).creation_flags(CREATE_NO_WINDOW).output().context("making the game's Windows program")?;
        if !made.status.success() {
            bail!("the game's Windows program was not made: {} {}", made.status, String::from_utf8_lossy(&made.stderr).trim());
        }
        Ok(())
    }

    /// Where everything is, for whatever runs the game's program: the same folders as this process has, by whichever way it found them.
    fn around(&self, run: &mut Command, luid: u64) {
        run.current_dir(self.folder)
            .env(card::ADAPTER_LUID, format!("{luid:016x}"))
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

    fn play(&self, program: &Path, job: &prepare::Job, later: Option<bool>, luid: u64, overlays: &str) -> Result<Start> {
        let mut run = Command::new(program);
        self.around(&mut run, luid);
        let nr_log = if std::env::var("LARP_OPTISCALER_XEFG").as_deref() == Ok("1") {
            let settings = crate::translate::settings_path(self.config, &[self.title.to_owned()]);
            optiscaler::configure(&mut run, self.folder, Some(&settings_text(&settings)))?;
            let vendor = card::cards().ok().and_then(|cards| cards.into_iter()
                .find(|(_, desc)| card::luid(desc.AdapterLuid) == luid).map(|(_, desc)| desc.VendorId));
            optiscaler::select_nr(&mut run, self.folder, vendor);
            self.logs.log.parent().and_then(|logs| optiscaler::keep_previous_logs(&run, self.folder, logs))
        } else {
            optiscaler::configure(&mut run, self.folder, None)?;
            None
        };
        run.env("TEQUILA_MOD_OVERLAYS",overlays);
        configure_fastermp(
            &mut run, self.run.game, self.beside, self.folder, &self.logs.log,
            std::env::var_os("LARP_MODS_DIR").map(PathBuf::from), larp_modman::env_off(),
        )?;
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
        if self.beside.join("dxgi.dll").is_file() && !self.folder.join("dxgi.dll").is_file() {
            println!("native         For Native mode, install ReShade or other DXGI overlays directly to {} (DirectX 12).", program.display());
        }
        let started = watch(&mut running, &log);
        if nr_log.is_some_and(|log| log.failed()) {
            eprintln!("native         DLSSNR-AMD: D3D12 initialization failed (MH_ERROR_MEMORY_ALLOC). NR remains loaded. See native\\dlssnr-amd.log.");
        }
        let code = match started? {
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
            self.around(&mut other, luid);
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
fn make(game: &Path, folder: &Path, source: &making::Source, job: &prepare::Job, standalone: bool) -> Result<Next> {
    let missing = making::missing(folder, source, &making::STEPS);
    if missing.is_empty() {
        return Ok(Next::On(0));
    }
    let will_do = !standalone && making::will_do(folder, source, &making::STEPS);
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
    let look = if standalone {
        &PREPARE_MAKING
    } else if will_do {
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
        Outcome::PlayNow if standalone => Next::Quit,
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

/// The classic version's switch for its own translations. In the environment of a player's Windows it reached the maker of the pack too, which then
/// left out our own versions of programs without a word, and with them a form Max Ray Tracing cannot do without.
const CLASSICS_SWITCH: &str = "LARP_PROMOTE_BINDINGS";

/// The pack is made, and named, as if that were not set. (So one that was made with it is made again.)
fn without_classics_switch() -> bool {
    let set = std::env::var_os(CLASSICS_SWITCH).is_some();
    if set {
        // SAFETY: only this thread runs yet that reads or writes the environment.
        unsafe { std::env::remove_var(CLASSICS_SWITCH) };
    }
    set
}

/// What a start has done in a process of its own (`tequila native-...`, not for players): its exit code. `None`: this process is something else.
pub(crate) fn helper() -> Option<i32> {
    let mut given = std::env::args_os().skip(1);
    let what = given.next()?;
    let what = what.to_str().filter(|what| what.starts_with("native-"))?.to_owned();
    let given: Vec<PathBuf> = given.map(PathBuf::from).collect();
    let dropped = matches!(&*what, "native-by" | "native-make") && without_classics_switch();
    larp_core::logging::init();
    if dropped {
        tracing::info!("{CLASSICS_SWITCH} is for the classic version: the native version's shaders are made without it");
    }
    let came = match (&*what, &given[..]) {
        ("native-card", []) => {
            println!("{}", preflight::look());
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

/// Reads an existing `.pcdata` `Kept::name` string from `program` if it is readable and carries a valid
/// `<build_id> <16-hex>` stamp. Missing, quarantined, or legacy unstamped programs return `None` so a fresh
/// per-install stamp is generated rather than sharing one global PE hash across every user.
fn read_stamped_program_name(program: &Path, build_id: &str) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(program).ok()?;
    let read_at = |file: &mut std::fs::File, at: u64, buf: &mut [u8]| -> std::io::Result<()> {
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(buf)
    };
    let mut dos = [0u8; 0x40];
    read_at(&mut file, 0, &mut dos).ok()?;
    let pe = u64::from(u32::from_le_bytes(dos[0x3c..].try_into().ok()?));
    if !dos.starts_with(b"MZ") || pe < 0x40 {
        return None;
    }
    let mut coff = [0u8; 24];
    read_at(&mut file, pe, &mut coff).ok()?;
    if !coff.starts_with(b"PE\0\0") {
        return None;
    }
    let count = usize::from(u16::from_le_bytes([coff[6], coff[7]])).min(96);
    let opt_size = u64::from(u16::from_le_bytes([coff[20], coff[21]]));
    let mut sections = vec![0u8; count * 40];
    read_at(&mut file, pe + 24 + opt_size, &mut sections).ok()?;
    let pcdata = sections.chunks_exact(40).find(|s| s.starts_with(b".pcdata\0"))?;
    let pcdata_rva = u32::from_le_bytes(pcdata[12..16].try_into().ok()?);
    let pcdata_raw_size = u32::from_le_bytes(pcdata[16..20].try_into().ok()?);
    let pcdata_raw_offset = u32::from_le_bytes(pcdata[20..24].try_into().ok()?);

    let mut kept = [0u8; 72];
    read_at(&mut file, u64::from(pcdata_raw_offset), &mut kept).ok()?;
    if !kept.starts_with(b"HUSTLER2") {
        return None;
    }
    let name_rva = u32::from_le_bytes(kept[64..68].try_into().ok()?);
    let delta = name_rva.checked_sub(pcdata_rva)?;
    if delta >= pcdata_raw_size {
        return None;
    }
    let max_len = u64::from(pcdata_raw_size - delta).min(256);
    file.seek(SeekFrom::Start(u64::from(pcdata_raw_offset) + u64::from(delta))).ok()?;
    let mut raw = Vec::new();
    file.take(max_len).read_to_end(&mut raw).ok()?;
    let end = raw.iter().position(|&b| b == 0)?;
    let name = std::str::from_utf8(&raw[..end]).ok()?;
    let stamp = name.strip_prefix(build_id)?.strip_prefix(' ')?;
    let valid = stamp.len() == 16 && stamp.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    valid.then(|| name.to_owned())
}

fn fresh_program_name(build_id: &str, program: &Path) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut hasher = blake3::Hasher::new();
    hasher.update(build_id.as_bytes());
    hasher.update(program.to_string_lossy().as_bytes());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    hasher.update(&now.to_le_bytes());
    hasher.update(&std::process::id().to_le_bytes());
    hasher.update(&COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    let local = 0u8;
    hasher.update(&(&raw const local as usize).to_le_bytes());
    let digest = hasher.finalize();
    let stamp: String = digest.as_bytes()[..8].iter().map(|b| format!("{b:02x}")).collect();
    format!("{build_id} {stamp}")
}

/// Returns the `.pcdata` version label for `program`: reuses an existing readable `<build_id> <16-hex>` stamp
/// so `tequila-native pc-program` avoids rewriting `native\tequila.exe` across launches, or creates a fresh
/// per-install stamp if missing, older, unstamped, or quarantined/unreadable.
fn program_name(program: &Path, build_id: &str) -> String {
    read_stamped_program_name(program, build_id).unwrap_or_else(|| fresh_program_name(build_id, program))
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
    fn present_sync_respects_the_managed_adapter_and_explicit_overrides() {
        const SYNC: &str = "TEQUILA_NR_PRESENT_SYNC";
        let dir = Scratch::new("nr-sync");
        let asi = dir.0.join("OptiScaler/plugins/dlssnr-amd.asi");
        std::fs::create_dir_all(asi.parent().unwrap()).unwrap();
        let check = |vendor, managed: bool, explicit: Option<&str>, expected: Option<&str>| {
            let mut run = std::process::Command::new("tequila.exe");
            if managed {
                run.env("TEQUILA_NATIVE_OPTI_NGX", "1");
            }
            if let Some(value) = explicit {
                run.env(SYNC, value);
            }
            optiscaler::select_nr(&mut run, &dir.0, vendor);
            let value = run.get_envs().find(|(key, _)| *key == SYNC).and_then(|(_, v)| v);
            assert_eq!(value, expected.map(std::ffi::OsStr::new));
        };
        check(Some(0x1002), true, None, None);
        std::fs::write(asi, b"test").unwrap();
        check(Some(0x1002), false, None, None);
        check(Some(0x10de), true, None, None);
        check(Some(0x8086), true, None, None);
        check(None, true, None, None);
        check(Some(0x1002), true, Some("0"), Some("0"));
        check(Some(0x1002), true, None, std::env::var_os(SYNC).is_none().then_some("1"));
    }

    #[test]
    fn standalone_preparation_accepts_the_game_its_folder_or_config_without_a_play_action() {
        let folder = Scratch::new("prepare-native");
        let game = folder.0.join(GAME);
        std::fs::write(&game, []).unwrap();
        assert_eq!(resolve_game_exe(std::slice::from_ref(&game), None).unwrap(), game);
        assert_eq!(resolve_game_exe(std::slice::from_ref(&folder.0), None).unwrap(), game);
        assert_eq!(resolve_game_exe(&[], Some(&folder.0)).unwrap(), game);
        assert!(resolve_game_exe(&[], None).is_err());
        assert!(PREPARE_MAKING.play.is_empty() && PREPARE_PIPELINES.play.is_empty());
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
    fn preflight_reads_the_profile_without_changing_it() {
        let at = Scratch::new("card-options");
        let file = at.0.join("settings.ini");
        assert_eq!(settings_text(&file), "");
        assert!(!file.exists());
        let text = "\u{feff}adapter = #2\r\nnvapi_cvv = on ; opt in\r\n";
        for bytes in [text.as_bytes().to_vec(), text.encode_utf16().flat_map(u16::to_le_bytes).collect(), text.encode_utf16().flat_map(u16::to_be_bytes).collect()] {
            std::fs::write(&file, &bytes).unwrap();
            assert_eq!(card::options(&settings_text(&file), None, None), card::Options { cvv: true, adapter: Some(2) });
            assert_eq!(std::fs::read(&file).unwrap(), bytes);
        }
    }

    #[test]
    fn one_worker_is_not_taken_for_all_of_them() {
        assert_eq!([None, Some(""), Some("0"), Some("1"), Some("8")].map(threads), [1, 1, 1, 2, 8]);
        assert_eq!([None, Some("default"), Some("off"), Some("On"), Some("1")].map(|v| card::options("", v, None).cvv), [false, false, false, true, true]);
    }

    #[test]
    fn fastermp_uses_the_first_active_pair_only() {
        let at = Scratch::new("fmp-order");
        let native = at.0.join("native");
        let root_mods = at.0.join("mods");
        let inner = native.join("mods");
        let custom = native.join("more mods");
        let game = at.0.join("game files").join(GAME);
        for dir in [&root_mods, &inner, &custom] {
            std::fs::create_dir_all(dir).unwrap();
        }
        let pair = |named: Option<&str>, disabled| {
            let mut child = Command::new("unused");
            configure_fastermp(&mut child, &game, &at.0, &native, &at.0.join("native.log"), named.map(PathBuf::from), disabled).unwrap();
            let env = |name| child.get_envs().find(|(k, _)| *k == std::ffi::OsStr::new(name)).and_then(|(_, v)| v.map(PathBuf::from));
            let mods = env("LARP_MODS");
            assert_eq!(env("TEQUILA_FMP_PAIR"), mods);
            assert_eq!(env("SIXM_CLIENT_DLL"), mods.as_ref().map(|d| d.join("sixm.dll")));
            assert_eq!(env("SIXM_HOST_LOG"), mods.as_ref().map(|_| at.0.join("sixm-host.log")));
            assert_eq!(env("LARP_GAME_EXE"), mods.as_ref().map(|_| game.clone()));
            mods
        };
        assert_eq!(pair(None, false), None);
        for file in ["sixm_host.dll", "sixm.dll"] { std::fs::write(inner.join(file), []).unwrap(); }
        assert_eq!(pair(None, false), Some(inner.clone()));
        std::fs::write(root_mods.join("sixm_host.dll"), []).unwrap();
        assert_eq!(pair(None, false), None);
        std::fs::write(root_mods.join("sixm.dll"), []).unwrap();
        assert_eq!(pair(None, false), Some(root_mods));
        for file in ["sixm_host.dll", "sixm.dll"] { std::fs::write(custom.join(file), []).unwrap(); }
        assert_eq!(pair(Some("more mods"), false), Some(custom));
        assert_eq!(pair(None, true), None);
        std::fs::write(inner.join(larp_modman::OFF_MARKER), []).unwrap();
        assert_eq!(pair(None, false), None);
    }

    #[test]
    fn fastermp_child_receives_both_paths() {
        const MARKER: &str = "TEQUILA_TEST_FMP_ROOT";
        if let Some(at) = std::env::var_os(MARKER).map(PathBuf::from) {
            assert_eq!(std::env::var_os("LARP_GAME_EXE").unwrap(), at.join("Joc cu spații").join(GAME).as_os_str());
            assert_eq!(std::env::var_os("LARP_MODS").unwrap(), at.join("mods").as_os_str());
            assert_eq!(std::env::var_os("SIXM_CLIENT_DLL").unwrap(), at.join("mods").join("sixm.dll").as_os_str());
            assert_eq!(std::env::var_os("SIXM_HOST_LOG").unwrap(), at.join("logs").join("sixm-host.log").as_os_str());
            assert_eq!(std::env::var_os("TEQUILA_FMP_PAIR").unwrap(), at.join("mods").as_os_str());
            assert_eq!(std::env::current_dir().unwrap(), at.join("native"));
            println!("FMP child paths OK");
            return;
        }
        let at = Scratch::new("fmp child");
        let native = at.0.join("native");
        std::fs::create_dir_all(&native).unwrap();
        std::fs::create_dir_all(at.0.join("mods")).unwrap();
        for file in ["sixm_host.dll", "sixm.dll"] { std::fs::write(at.0.join("mods").join(file), []).unwrap(); }
        let mut child = Command::new(std::env::current_exe().unwrap());
        child.args(["--exact", "native::tests::fastermp_child_receives_both_paths", "--nocapture"])
            .env(MARKER, &at.0).current_dir(&native);
        configure_fastermp(&mut child, &at.0.join("Joc cu spații").join(GAME), &at.0, &native, &at.0.join("logs").join("tequila-native.log"), None, false).unwrap();
        let output = child.output().unwrap();
        assert!(output.status.success() && String::from_utf8_lossy(&output.stdout).contains("FMP child paths OK"), "{output:?}");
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
        let native = Native { run: &run, title: &title, beside: &at.0, folder: &folder, logs: &logs, config: &config, threads: 1, options: card::Options::default() };
        let mut command = Command::new("x");
        native.around(&mut command, 0xfedc_ba98_0000_0012);
        let of = |name: &str| command.get_envs().find(|(k, _)| *k == name).and_then(|(_, v)| Some(PathBuf::from(v?)));
        assert_eq!((of("LARP_GAME_DIR"), of("LARP_DATA_DIR"), of("LARP_CACHE_DIR")), (Some(title.clone()), Some(at.0.join("data")), Some(at.0.join("cache"))));
        assert_eq!(command.get_current_dir(), Some(&*folder));
        assert_eq!(of(card::ADAPTER_LUID), Some("fedcba9800000012".into()));
        assert_eq!(of("LARP_PC_RENDER_SHARED"), None);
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

    #[test]
    fn program_name_rotates_when_missing_or_unstamped_and_stays_stable_when_present() {
        let at = Scratch::new("program-name");
        let exe = at.0.join("tequila.exe");
        let a = program_name(&exe, "0.7.2-test");
        let b = program_name(&exe, "0.7.2-test");
        assert!(a.starts_with("0.7.2-test "));
        assert_eq!(a.len(), "0.7.2-test ".len() + 16);
        assert_ne!(a, b);

        // Build a synthetic minimal PE with `.pcdata` carrying either a legacy unstamped label or `a`.
        let make_pe = |label: &str| {
            let mut pe = vec![0u8; 0x400];
            pe[0..2].copy_from_slice(b"MZ");
            pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
            pe[0x80..0x84].copy_from_slice(b"PE\0\0");
            pe[0x86..0x88].copy_from_slice(&1u16.to_le_bytes());
            pe[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes());
            let sec = 0x80 + 24 + 0xF0;
            pe[sec..sec + 8].copy_from_slice(b".pcdata\0");
            pe[sec + 8..sec + 12].copy_from_slice(&0x100u32.to_le_bytes());
            pe[sec + 12..sec + 16].copy_from_slice(&0x1000u32.to_le_bytes());
            pe[sec + 16..sec + 20].copy_from_slice(&0x100u32.to_le_bytes());
            pe[sec + 20..sec + 24].copy_from_slice(&0x200u32.to_le_bytes());
            pe[0x200..0x208].copy_from_slice(b"HUSTLER2");
            let name_rva = 0x1000u32 + 72;
            pe[0x200 + 64..0x200 + 68].copy_from_slice(&name_rva.to_le_bytes());
            let bytes = label.as_bytes();
            pe[0x248..0x248 + bytes.len()].copy_from_slice(bytes);
            pe
        };

        std::fs::write(&exe, make_pe("0.7.2-test")).unwrap();
        assert_ne!(program_name(&exe, "0.7.2-test"), "0.7.2-test");

        std::fs::write(&exe, make_pe(&a)).unwrap();
        assert_eq!(program_name(&exe, "0.7.2-test"), a);
        assert_ne!(program_name(&exe, "0.7.3-test"), a);
    }
}
