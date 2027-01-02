//! `--prepare`: the setup step of RecompLauncher ([`crate::recomp`]). It runs once after the player has chosen a game
//! folder, and once more before the first start of every new release, so it is quick when there is nothing to do.
//!
//! RecompLauncher reads what is printed: `progress 0.4 Text`, and `wrong-input game Reason` to have the player choose
//! another folder. While the number stays the same it takes the step for a check and shows no window. After an exit
//! code that is not 0, the last line is the reason the player sees.

use std::{fs, io::Write, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    config::Config,
    pcsetup::{self, GameFolder},
    process,
    recomp::{self, Arguments, Refusal},
    runtimes, settings,
};

/// The runtimes that come from NVIDIA itself. The others stay on the launcher's Runtimes page, where the player sees
/// whose they are.
const NVIDIA: &[&str] = &["dlss", "dlss-rr", "streamline"];
/// Where the progress of a check stays.
const CHECK: f64 = 0.01;

/// `setup/ready.json`: the step is done. RecompLauncher only looks whether it is there.
#[derive(Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct Ready {
    version: String,
    nvidia: bool,
}

fn say(line: impl std::fmt::Display) {
    // (Whoever does not read has closed the pipe. That is no reason to stop.)
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", line.to_string().replace(['\r', '\n'], " "));
    let _ = out.flush();
}

/// The exit code.
pub fn run(arguments: &Arguments) -> i32 {
    let Some(data) = recomp::data() else {
        say("--prepare is the setup step of RecompLauncher, which names the folder for the saves and settings.");
        return recomp::NOT_STARTED;
    };
    say(format_args!("progress {CHECK} Checking your copy"));
    // (Whether it can be read. RecompLauncher reads the file again before the start.)
    let config = Config::load(data).unwrap_or_else(|error| {
        say(format_args!("The launcher's settings could not be read and are set back: {error:#}"));
        Config::initial(data)
    });
    match prepare(data, &config, arguments.nvidia, &say_all) {
        Ok(()) => 0,
        Err(refusal) => {
            if refusal.code == recomp::NO_GAME {
                say(format_args!("wrong-input game {refusal}"));
            }
            say(&refusal);
            refusal.code
        }
    }
}

fn say_all(line: &str) {
    say(line);
}

fn prepare(data: &Path, config: &Config, nvidia: bool, say: &dyn Fn(&str)) -> Result<(), Refusal> {
    let refuse = |code, why: String| Refusal { code, why };
    if let Some(why) = wrong_folder(&config.paths.game_dir) {
        return Err(refuse(recomp::NO_GAME, why));
    }
    recomp::ready(config)?;
    let root = process::runtime_dir(&config.paths.larp_exe).map_err(|why| refuse(recomp::NO_ENGINE, format!("{why:#}")))?;
    // Whole, so that a key RecompLauncher adds later is not taken for a file of an old version. What the player chose
    // is in it already.
    config.save(data).map_err(|why| refuse(recomp::NOT_WRITABLE, format!("The settings could not be saved: {why:#}")))?;
    for dir in [root.join("mods"), data.join("pictures")] {
        // (Its buttons open them. Without them the game makes its own.)
        let _ = fs::create_dir_all(dir);
    }

    let done = data.join("setup").join("ready.json");
    let wanted = if nvidia { runtimes::missing(&root, NVIDIA) } else { Vec::new() };
    if !wanted.is_empty() {
        let _ = fs::remove_file(&done);
        let progress = Steps::new(wanted.len());
        for (at, id) in wanted.iter().enumerate() {
            runtimes::fetch_package(&root, id, &|now| {
                if let Some(line) = progress.line(at, now.title, now.bytes, now.total) {
                    say(&line);
                }
            })
            .map_err(|why| {
                let why = format!("NVIDIA's files could not be downloaded: {why:#}. Try again, or turn that option off: the game plays without them.");
                refuse(recomp::NOT_STARTED, why)
            })?;
        }
    }
    let ready = Ready { version: env!("CARGO_PKG_VERSION").into(), nvidia };
    let text = serde_json::to_vec_pretty(&ready).unwrap_or_default();
    fs::create_dir_all(data.join("setup"))
        .map_err(Into::into)
        .and_then(|()| settings::atomic_write(&done, &text))
        .map_err(|why| refuse(recomp::NOT_WRITABLE, format!("The setup could not be noted: {why:#}")))?;
    say(if wanted.is_empty() { "progress 1 Already built" } else { "progress 1 Ready" });
    Ok(())
}

/// What the player reads beside the folder they chose.
fn wrong_folder(game: &Path) -> Option<String> {
    let lacks = |names: &[&str]| format!("Not in this folder: {}. Choose the folder that holds them.", names.join(", "));
    match pcsetup::game_folder(game) {
        GameFolder::Whole => None,
        GameFolder::Gone => Some("This folder is not there. If it is on another drive, connect that drive.".into()),
        GameFolder::Closed(error) => Some(format!("This folder cannot be read. Windows says: {error}")),
        GameFolder::ClosedFiles(names, error) => Some(format!("Windows does not let these files be read: {}. It says: {error}", names.join(", "))),
        GameFolder::Lacks(names) => Some(lacks(&names)),
    }
}

/// Progress over several downloads, a line for each whole percent.
struct Steps {
    count: usize,
    last: std::cell::Cell<u32>,
}

impl Steps {
    fn new(count: usize) -> Self {
        Self { count, last: std::cell::Cell::new(0) }
    }

    /// Between the check's number and 1, which only the end has.
    fn line(&self, at: usize, title: &str, bytes: u64, total: Option<u64>) -> Option<String> {
        let part = total.filter(|&total| total > 0).map_or(0.0, |total| (bytes as f64 / total as f64).min(1.0));
        let whole = (at as f64 + part) / self.count as f64;
        let percent = (2.0 + whole * 97.0) as u32;
        // (Verifying and installing come after the download, with no bytes of their own.)
        (percent > self.last.get()).then(|| {
            self.last.set(percent);
            format!("progress {:.2} Downloading {title}", f64::from(percent) / 100.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// An install and a game folder that has all that is checked.
    fn setting() -> (tempfile::TempDir, Config) {
        let tmp = tempfile::tempdir().unwrap();
        let (root, game) = (tmp.path().join("tequila"), tmp.path().join("game"));
        for name in pcsetup::GAME_FILES {
            let file = game.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, b"MZ").unwrap();
        }
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("tequila.exe"), b"MZ").unwrap();
        let mut config = Config::default();
        config.paths.game_dir = game;
        config.paths.larp_exe = root.join("tequila.exe");
        config.paths.data_dir = root.join("recompdata/data");
        config.paths.cache_dir = root.join("recompdata/cache");
        (tmp, config)
    }

    fn step(data: &Path, config: &Config, nvidia: bool) -> (Result<(), Refusal>, Vec<String>) {
        let lines = RefCell::new(Vec::new());
        let result = prepare(data, config, nvidia, &|line| lines.borrow_mut().push(line.to_owned()));
        (result, lines.into_inner())
    }

    #[test]
    fn with_nothing_to_fetch_it_stays_a_check_and_leaves_its_marks() {
        let (tmp, mut config) = setting();
        config.launch.skip_intro = true;
        let data = tmp.path().join("tequila/recompdata");
        for _ in 0..2 {
            let (result, lines) = step(&data, &config, false);
            result.unwrap();
            assert_eq!(lines, ["progress 1 Already built"]);
        }
        let ready: Ready = serde_json::from_slice(&fs::read(data.join("setup/ready.json")).unwrap()).unwrap();
        assert_eq!(ready, Ready { version: env!("CARGO_PKG_VERSION").into(), nvidia: false });
        // What was chosen before is kept, and the file is whole.
        assert_eq!(Config::load(&data).unwrap(), config);
        assert!(tmp.path().join("tequila/mods").is_dir());
    }

    #[test]
    fn a_wrong_folder_is_told_before_anything_is_written() {
        let (tmp, mut config) = setting();
        let data = tmp.path().join("tequila/recompdata");
        config.paths.game_dir = tmp.path().join("tequila");
        let (result, lines) = step(&data, &config, false);
        let refusal = result.unwrap_err();
        assert_eq!(refusal.code, recomp::NO_GAME);
        assert!(refusal.why.contains(crate::config::GAME_EXE), "{refusal}");
        assert!(lines.is_empty() && !data.exists());
    }

    #[test]
    fn progress_rises_within_its_bounds() {
        let steps = Steps::new(2);
        let line = |at, bytes, total| steps.line(at, "DLSS", bytes, total);
        assert_eq!(line(0, 0, None).unwrap(), "progress 0.02 Downloading DLSS");
        assert_eq!(line(0, 0, Some(100)), None);
        assert_eq!(line(0, 100, Some(100)).unwrap(), "progress 0.50 Downloading DLSS");
        assert_eq!(line(0, 0, None), None, "no way back");
        assert_eq!(line(1, 200, Some(100)).unwrap(), "progress 0.99 Downloading DLSS");
    }
}
