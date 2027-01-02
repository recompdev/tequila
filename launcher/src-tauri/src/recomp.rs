//! Another launcher that looks after this copy of TEQUILA: RecompLauncher (<https://recomplauncher.com>).
//!
//! It installs and updates the release by itself, hands over the player's game folder, and keeps everything a game
//! writes in one folder of the install (`recompdata`), which it backs up and removes with the game. So under it:
//!
//! - the settings, saves, caches and logs lie in that folder, whatever a saved configuration says;
//! - nothing is written to the game's folder, and nobody is asked for administrator rights at a start;
//! - TEQUILA does not look for updates of its own ([`crate::updater`]);
//! - `--play` ends with a code `recomplauncher.json` explains, in place of a message box.
//!
//! This is the only file that knows of it: the others ask [`host`], [`data`] or [`impose`].

use std::{
    ffi::{OsStr, OsString},
    fmt, fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

use anyhow::Result;

use crate::{
    bindings,
    config::{self, Config, GAME_EXE},
    game_state, native,
};

/// The folder it keeps for a game, beside the game's program.
const FOLDER: &str = "recompdata";
/// Tells both engines where the player's pictures and exported saves go, in place of the folders of Windows and of the
/// game. (Not `LARP_`: those count for the classic version's pipelines.)
pub const USER_DIR_ENV: &str = "TEQUILA_USER_DIR";

/// The game folder is not there, or is another one. (These codes are explained in `recomplauncher.json`.)
pub const NO_GAME: i32 = 20;
pub const RUNNING: i32 = 21;
pub const NOT_WRITABLE: i32 = 22;
pub const NO_ENGINE: i32 = 23;
pub const NOT_STARTED: i32 = 24;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Host {
    /// Where everything goes. `None`: it started a release without a `recomplauncher.json`, and names no folder.
    pub data: Option<PathBuf>,
    /// The folder of `tequila-launcher.exe`.
    root: PathBuf,
}

/// What the command line asks for. Anything unknown is passed over, as before there were others than `--play`.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Arguments {
    /// Starts the game with the saved settings, without the launcher's window (for a shortcut, Steam or RecompLauncher).
    pub play: bool,
    /// Shows the launcher's window, also with `--play`.
    pub window: bool,
    /// The setup step of RecompLauncher ([`crate::prepare`]).
    pub prepare: bool,
    /// With `--prepare`: the player took NVIDIA's license there and wants its runtimes.
    pub nvidia: bool,
    /// The game folder, in place of the saved one.
    pub game: Option<PathBuf>,
}

struct Session {
    host: Option<Host>,
    game: Option<PathBuf>,
}

static SESSION: OnceLock<Session> = OnceLock::new();

/// Once, before anything is read or written.
pub fn begin(host: Option<Host>, game: Option<PathBuf>) {
    let _ = SESSION.set(Session { host, game });
}

pub fn host() -> Option<&'static Host> {
    SESSION.get()?.host.as_ref()
}

/// The folder that takes all this launcher and the game write, if there is one.
pub fn data() -> Option<&'static Path> {
    host()?.data.as_deref()
}

/// How this launcher was started. A window opened from the install folder by hand has none of the variables, and finds
/// the saves and settings by the folder.
pub fn detect(var: impl Fn(&str) -> Option<OsString>, root: &Path) -> Option<Host> {
    let started = var("RECOMPLAUNCHER").is_some_and(|v| v == "1");
    let given = var("RECOMPLAUNCHER_DATA").map(PathBuf::from).filter(|dir| started && dir.is_absolute());
    let data = given.or_else(|| Some(root.join(FOLDER)).filter(|dir| dir.is_dir()));
    (started || data.is_some()).then(|| Host { data, root: root.to_owned() })
}

pub fn arguments(args: impl IntoIterator<Item = OsString>) -> Arguments {
    let mut found = Arguments::default();
    // (The first one is the program itself.)
    let mut args = args.into_iter().skip(1).peekable();
    while let Some(arg) = args.next() {
        let is = |name: &str| arg.eq_ignore_ascii_case(name);
        if is("--play") {
            found.play = true;
        } else if is("--window") {
            found.window = true;
        } else if is("--prepare") {
            found.prepare = true;
        } else if is("--with=nvidia") {
            found.nvidia = true;
        } else if is("--game") {
            // (Its folder is left out where the player has not chosen one.)
            if let Some(dir) = args.next_if(|next| !next.to_string_lossy().starts_with("--")) {
                found.game = folder(&dir);
            }
        } else if let Some(dir) = arg.to_str().and_then(|arg| arg.split_once('=')).filter(|(name, _)| name.eq_ignore_ascii_case("--game")) {
            found.game = folder(OsStr::new(dir.1));
        }
    }
    found
}

fn folder(given: &OsStr) -> Option<PathBuf> {
    let given = Path::new(given);
    (!given.as_os_str().is_empty()).then(|| std::path::absolute(given).unwrap_or_else(|_| given.to_owned()))
}

/// Puts what was handed over in place of what the configuration says. It is in every configuration that is read: the
/// file may come from another PC, or from a time before RecompLauncher.
pub fn impose(config: &mut Config) {
    if let Some(session) = SESSION.get() {
        apply(session.host.as_ref(), session.game.as_deref(), config);
    }
}

/// The page hands back the whole configuration when it saves. Its folders are not the player's to choose there; the
/// game folder is.
pub fn keep_folders(config: &mut Config) {
    apply(host(), None, config);
}

fn apply(host: Option<&Host>, game: Option<&Path>, config: &mut Config) {
    let paths = &mut config.paths;
    if let Some(game) = game {
        paths.game_dir = game.to_owned();
    }
    let Some(Host { data: Some(data), root }) = host else { return };
    paths.larp_exe = root.join("tequila.exe");
    paths.data_dir = data.join("data");
    paths.cache_dir = data.join("cache");
    let keys = paths.data_dir.join("bindings.ini");
    let there = keys.is_file()
        || fs::create_dir_all(&paths.data_dir).is_ok() && bindings::save(&keys, bindings::Bindings::default()).is_ok();
    // (A file that is not there is refused at every save. Without one the start makes it, in the same folder.)
    paths.bindings = if there { keys } else { PathBuf::new() };
}

/// Why nothing was started, with the code for it.
#[derive(Debug)]
pub struct Refusal {
    pub code: i32,
    pub why: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.why)
    }
}

impl std::error::Error for Refusal {}

fn refuse(code: i32, why: impl fmt::Display) -> Refusal {
    Refusal { code, why: format!("{why:#}") }
}

/// Whether this configuration can play, and else why not: RecompLauncher shows the player a text for each code.
pub fn ready(config: &Config) -> Result<(), Refusal> {
    config::validate_path("gameDir", &config.paths.game_dir).map_err(|why| {
        let none = config.paths.game_dir.as_os_str().is_empty();
        refuse(NO_GAME, if none { anyhow::anyhow!("No game folder was chosen. Choose the folder with {GAME_EXE}") } else { why })
    })?;
    config::validate_path("larpExe", &config.paths.larp_exe).map_err(|why| refuse(NO_ENGINE, why))?;
    for (key, dir) in [("dataDir", &config.paths.data_dir), ("cacheDir", &config.paths.cache_dir)] {
        config::validate_path(key, dir).map_err(|why| refuse(NOT_WRITABLE, why))?;
    }
    Ok(())
}

/// [`ready`], and no game runs yet.
pub fn may_start(config: &Config) -> Result<(), Refusal> {
    ready(config)?;
    if native::running() || game_state::sample(None, None).is_some() {
        return Err(refuse(RUNNING, native::RUNNING));
    }
    Ok(())
}

/// The game began and then failed: its own exit code.
#[derive(Debug)]
pub struct GameFailed {
    pub code: Option<i32>,
    pub why: String,
}

impl fmt::Display for GameFailed {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.why)
    }
}

impl std::error::Error for GameFailed {}

/// The code `--play` ends with. A crash of the game keeps its own, so that RecompLauncher tells it as one.
pub fn exit_code(result: &Result<()>) -> i32 {
    let Err(error) = result else { return 0 };
    if let Some(refusal) = error.downcast_ref::<Refusal>() {
        return refusal.code;
    }
    error.downcast_ref::<GameFailed>().and_then(|failed| failed.code).filter(|&code| code != 0).unwrap_or(NOT_STARTED)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(set: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let set: Vec<(String, OsString)> = set.iter().map(|(k, v)| (k.to_string(), v.into())).collect();
        move |name| set.iter().find(|(key, _)| key == name).map(|(_, value)| value.clone())
    }

    fn args(given: &[&str]) -> Arguments {
        arguments(std::iter::once("tequila-launcher.exe").chain(given.iter().copied()).map(OsString::from))
    }

    #[test]
    fn it_is_found_by_its_variables_or_by_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let elsewhere = root.join("library").join("recompdata");
        let given = elsewhere.to_str().unwrap();
        assert_eq!(detect(env(&[]), root), None);
        assert_eq!(detect(env(&[("RECOMPLAUNCHER", "0")]), root), None);
        // A release without its file gets no folder, and is not to update itself either.
        assert_eq!(detect(env(&[("RECOMPLAUNCHER", "1")]), root), Some(Host { data: None, root: root.to_owned() }));
        let set = [("RECOMPLAUNCHER", "1"), ("RECOMPLAUNCHER_DATA", given)];
        assert_eq!(detect(env(&set), root).unwrap().data.as_deref(), Some(elsewhere.as_path()));
        assert_eq!(detect(env(&set[1..]), root), None);
        assert_eq!(detect(env(&[set[0], ("RECOMPLAUNCHER_DATA", "recompdata")]), root).unwrap().data, None);
        // Opened from the folder by hand.
        fs::create_dir(root.join(FOLDER)).unwrap();
        assert_eq!(detect(env(&[]), root).unwrap().data, Some(root.join(FOLDER)));
        assert_eq!(detect(env(&set), root).unwrap().data.as_deref(), Some(elsewhere.as_path()));
    }

    #[test]
    fn arguments_are_read_in_any_order_and_unknown_ones_passed_over() {
        assert_eq!(args(&[]), Arguments::default());
        assert_eq!(args(&["--other", "play", "--play=1", "--player"]), Arguments::default());
        let game = Path::new(r"D:\Jogos\Edição 6 = a\");
        for given in [&["--PLAY", r"--game=D:\Jogos\Edição 6 = a\"][..], &["--game", r"D:\Jogos\Edição 6 = a\", "--play"]] {
            assert_eq!(args(given), Arguments { play: true, game: Some(game.to_owned()), ..Default::default() }, "{given:?}");
        }
        // What the player has not chosen is left out.
        for given in [&["--game", "--play"][..], &["--game=", "--play"], &["--play", "--game"]] {
            assert_eq!(args(given), Arguments { play: true, ..Default::default() }, "{given:?}");
        }
        let prepare = args(&["--prepare", "--with=nvidia", "--window"]);
        assert!(prepare.prepare && prepare.nvidia && prepare.window && !prepare.play);
        assert!(args(&["--game=game"]).game.unwrap().is_absolute());
    }

    #[test]
    fn its_folder_wins_over_a_saved_configuration() {
        let tmp = tempfile::tempdir().unwrap();
        let (root, game) = (tmp.path().join("tequila"), tmp.path().join("game"));
        fs::create_dir_all(game.join("data")).unwrap();
        fs::write(game.join("bindings.ini"), "MoveUp = Up\n").unwrap();
        let data = root.join(FOLDER);
        let mut config = Config::default();
        config.paths.game_dir = "E:/old".into();
        config.paths.data_dir = game.join("data");
        config.paths.bindings = game.join("bindings.ini");
        config.launch.skip_intro = true;
        let saved = config.clone();

        // Without a folder of its own only the game folder counts.
        apply(Some(&Host { data: None, root: root.clone() }), Some(&game), &mut config);
        assert_eq!((&config.paths.game_dir, &config.paths.data_dir), (&game, &saved.paths.data_dir));

        let host = Host { data: Some(data.clone()), root: root.clone() };
        apply(Some(&host), None, &mut config);
        assert_eq!(config.paths.game_dir, game);
        assert_eq!(config.paths.larp_exe, root.join("tequila.exe"));
        assert_eq!(config.paths.data_dir, data.join("data"));
        assert_eq!(config.paths.cache_dir, data.join("cache"));
        assert_eq!(config.paths.bindings, data.join("data/bindings.ini"));
        assert!(config.paths.bindings.is_file());
        assert_eq!(config.launch, saved.launch);
        assert_eq!(fs::read(game.join("bindings.ini")).unwrap(), b"MoveUp = Up\n");

        // The player's keys stay.
        fs::write(&config.paths.bindings, "MoveUp = Up\n").unwrap();
        apply(Some(&host), None, &mut config);
        assert_eq!(fs::read(&config.paths.bindings).unwrap(), b"MoveUp = Up\n");
    }

    #[test]
    fn each_reason_not_to_start_has_its_code() {
        let tmp = tempfile::tempdir().unwrap();
        let (root, game) = (tmp.path().join("tequila"), tmp.path().join("game"));
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(&root).unwrap();
        let mut config = Config::default();
        let code = |config: &Config| ready(config).err().map(|refusal| refusal.code);
        assert_eq!(code(&config), Some(NO_GAME));
        apply(Some(&Host { data: Some(root.join(FOLDER)), root: root.clone() }), Some(&game), &mut config);
        assert_eq!(code(&config), Some(NO_GAME));
        fs::write(game.join(GAME_EXE), b"MZ").unwrap();
        assert_eq!(code(&config), Some(NO_ENGINE));
        fs::write(root.join("tequila.exe"), b"MZ").unwrap();
        assert_eq!(code(&config), None);
        // A file where the folder should be.
        config.paths.cache_dir = root.join("tequila.exe");
        assert_eq!(code(&config), Some(NOT_WRITABLE));
    }

    /// `recomplauncher.json` names keys, values, files and codes of this launcher and of the game.
    #[test]
    fn its_file_fits_the_program() {
        use serde_json::Value;
        let file: Value = serde_json::from_str(include_str!("../../../recomplauncher.json")).unwrap();
        let data = Path::new("data-folder");
        let place = |text: &Value| PathBuf::from(text.as_str().unwrap().replace("{data}", "data-folder"));
        let words = |list: &Value| -> Vec<String> { list.as_array().unwrap().iter().map(|word| word.as_str().unwrap().to_owned()).collect() };

        for (step, play) in [("start", true), ("prepare", false)] {
            assert_eq!(words(&file[step]["program"]), ["tequila-launcher.exe"]);
            let given: Vec<String> = words(&file[step]["args"]).iter().map(|word| word.replace("{input:game}", "D:/game")).collect();
            let given = args(&given.iter().map(String::as_str).collect::<Vec<_>>());
            assert_eq!((given.play, given.prepare, given.game.is_some()), (play, !play, true), "{step}");
        }
        assert!(args(&[&words(&file["prepare"]["options"][0]["args"])[0]]).nvidia);
        assert_eq!(file["inputs"][0]["check"]["file"], GAME_EXE);

        let paths = Config { paths: config::Paths { data_dir: data.join("data"), ..Default::default() }, ..Config::default() }.paths;
        assert_eq!(place(&file["config"][0]["file"][0]["path"]), crate::settings::path(&paths.data_dir));
        assert_eq!(place(&file["config"][1]["file"][0]["path"]), data.join("launcher-config.json"));
        for setting in file["settings"].as_array().unwrap() {
            let choices = setting["choices"].as_array().unwrap();
            if setting["in"] == "args" {
                assert_eq!(words(&choices[1]["args"]), ["--window"]);
                continue;
            }
            let sets = choices.iter().map(|choice| &choice["set"]).chain([&setting["defaults"]]);
            for (key, value) in sets.flat_map(|set| set.as_object().unwrap()) {
                let value = value.as_str().unwrap();
                if setting["in"] == "launcher" {
                    let mut whole = serde_json::to_value(Config::default()).unwrap();
                    let at = whole.pointer_mut(&format!("/{key}")).unwrap_or_else(|| panic!("no {key}"));
                    *at = serde_json::from_str(value).unwrap();
                    serde_json::from_value::<Config>(whole).unwrap().validate().unwrap();
                } else {
                    assert!(crate::settings::valid_choice(key, value), "{key} = {value}");
                }
            }
        }
        // There is one engine, and so nothing to choose.
        assert!(!include_str!("../../../recomplauncher.json").contains("launch/engine"));
        for code in [NO_GAME, RUNNING, NOT_WRITABLE, NO_ENGINE, NOT_STARTED] {
            assert!(file["exit_codes"][code.to_string()].is_string(), "{code}");
        }
        assert_eq!(file["exit_codes"].as_object().unwrap().len(), 5);
    }

    #[test]
    fn the_exit_code_tells_a_refusal_from_a_crash() {
        let failed = |code| Err(GameFailed { code, why: "why".into() }.into());
        assert_eq!(exit_code(&Ok(())), 0);
        assert_eq!(exit_code(&Err(refuse(RUNNING, "why").into())), RUNNING);
        assert_eq!(exit_code(&Err(anyhow::Error::from(refuse(NO_GAME, "why")).context("more"))), NO_GAME);
        assert_eq!(exit_code(&failed(Some(0xC000_0005_u32 as i32))), 0xC000_0005_u32 as i32);
        for never in [failed(None), failed(Some(0)), Err(anyhow::anyhow!("why"))] {
            assert_eq!(exit_code(&never), NOT_STARTED);
        }
    }
}
