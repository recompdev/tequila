//! Homestead goes first. It looks for the game on a thread of its own, so that its DLL is loaded does not say that it has found it, and a mod that
//! changes the game's program meanwhile can keep it from doing so. So the others wait until its log says that it has, [`LIMIT`] at most.
//!
//! Only where Homestead is: without it nothing here waits or changes an order. `TEQUILA_HOMESTEAD_START=0` turns it off with it, too.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Homestead's file, as an entry of a load order.
const DLL: &str = "homestead.dll";
/// So long the other mods wait for it.
const LIMIT: Duration = Duration::from_secs(3);
/// So much of its log is looked at: what it says while it starts.
const READ: u64 = 64 << 10;

/// How Homestead is installed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Layout {
    /// Without VISE.
    Alone,
    /// VISE is beside this program, and a loader in the mods folder starts it: nobody here does.
    Bridge,
}

/// The first of the mods folders `dirs` that has its DLL: that copy is the one the loader takes.
pub(super) fn home(dirs: &[PathBuf]) -> Option<&PathBuf> {
    dirs.iter().find(|dir| dir.join(DLL).is_file())
}

/// How it is installed in the mods folders `dirs` ([`home`]), for the program in the folder `program`. `None`: it is not there, or only part of VISE
/// is, and everything goes as without this.
pub(super) fn layout(program: Option<&Path>, dirs: &[PathBuf]) -> Option<Layout> {
    const CORE: &str = "vise_core.dll";
    let (program, dir) = (program?, home(dirs)?);
    if !dir.join("Homestead/natives.tsv").is_file() {
        return None;
    }
    let bridge = [CORE, "ViceHook.dll", "xinput1_4.dll"].iter().all(|name| program.join(name).is_file()) && dirs.iter().any(|d| d.join("xinput1_4.dll").is_file());
    let mut places = [Some(program), program.parent()].into_iter().flatten().chain(dirs.iter().map(PathBuf::as_path));
    if bridge { Some(Layout::Bridge) } else { (!places.any(|p| p.join(CORE).exists())).then_some(Layout::Alone) }
}

/// Homestead first in a load order as it was read; the others stay as they are. (Nobody writes this to `load-order.txt`.)
pub(super) fn first(order: &mut Vec<String>) {
    order.retain(|name| !name.eq_ignore_ascii_case(DLL));
    order.insert(0, DLL.to_owned());
}

pub(super) fn is(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.eq_ignore_ascii_case(DLL))
}

/// What its log says of this process.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Says {
    Nothing,
    /// It is there, but there is no word of the game.
    Loaded,
    Found,
}

/// (`[    0.504] game image (Xbox Series 1.0.2.1) at 0x1234`, whatever version it names.)
fn says(text: &str, pid: u32) -> Says {
    let mut said = Says::Nothing;
    for line in text.lines() {
        if let Some((_, id)) = line.split_once("loaded into process ") {
            said = if id.trim().parse() == Ok(pid) { Says::Loaded } else { Says::Nothing };
        } else if said == Says::Loaded && line.split_once("] game image (").is_some_and(|(_, rest)| rest.contains(") at ")) {
            return Says::Found;
        }
    }
    said
}

/// Its log before it is loaded: what stands there already is of other times.
pub(super) struct Start {
    log: PathBuf,
    len: u64,
    begins: Vec<u8>,
}

fn part(log: &Path, at: u64, len: u64) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(log)?;
    file.seek(SeekFrom::Start(at))?;
    let mut bytes = Vec::new();
    file.take(len).read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl Start {
    pub(super) fn before(dir: &Path) -> Start {
        let log = dir.join("Homestead/homestead.log");
        let len = std::fs::metadata(&log).map_or(0, |m| m.len());
        let begins = part(&log, 0, len.min(256)).unwrap_or_default();
        Start { log, len, begins }
    }

    fn look(&self, pid: u32) -> std::io::Result<Says> {
        // (It may also have begun its log anew, and be further than the old one was.)
        let goes_on = std::fs::metadata(&self.log)?.len() >= self.len && part(&self.log, 0, self.begins.len() as u64)? == self.begins;
        let bytes = part(&self.log, if goes_on { self.len } else { 0 }, READ)?;
        Ok(says(&String::from_utf8_lossy(&bytes), pid))
    }

    fn wait_for(&self, pid: u32, limit: Duration) -> Says {
        let began = Instant::now();
        loop {
            let said = self.look(pid).unwrap_or(Says::Nothing);
            if said == Says::Found || began.elapsed() >= limit {
                return said;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Homestead is loaded: until it has found the game, or for [`LIMIT`].
    pub(super) fn wait(&self) {
        let began = Instant::now();
        let said = self.wait_for(std::process::id(), LIMIT);
        let (waited_ms, log) = (began.elapsed().as_millis() as u64, self.log.display());
        match said {
            Says::Found => tracing::info!(waited_ms, "mods: Homestead has found the game; the other mods are loaded now"),
            Says::Loaded => tracing::warn!(
                waited_ms,
                %log,
                "mods: Homestead's log does not say that it found the game; the other mods are loaded all the same. If Homestead works and every start says this, \
                 its log is worded differently by now: TEQUILA_HOMESTEAD_START=0 leaves out the wait"
            ),
            Says::Nothing => tracing::warn!(
                waited_ms,
                %log,
                "mods: Homestead's log says nothing of this start; the other mods are loaded all the same (TEQUILA_HOMESTEAD_START=0 leaves out the wait)"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Temp;
    use super::*;

    const START: &str = "[    0.000] homestead 0.4.0 (the player's build) loaded into process 21480\r\n";
    const FOUND: &str = "[    0.504] game image (Xbox Series 1.0.2.1) at 0x1234\r\n";

    #[test]
    fn it_goes_first_and_the_others_keep_their_order() {
        let mut order = ["A.dll", "HOMEstead.dll", "B.dll"].map(str::to_owned).to_vec();
        first(&mut order);
        first(&mut order);
        assert_eq!(order, ["homestead.dll", "A.dll", "B.dll"]);
        assert!(is(Path::new("m/Homestead.DLL")) && !is(Path::new("m/homestead.asi")));
    }

    #[test]
    fn it_counts_alone_or_with_all_of_vise() {
        let temp = Temp::new("homestead-layout");
        temp.write("native/readme.txt", "");
        temp.write("mods/other.dll", "");
        let (native, dirs) = (temp.0.join("native"), [temp.0.join("mods"), temp.0.join("native/mods")]);
        let layout = || layout(Some(&native), &dirs);
        assert_eq!(layout(), None, "it is not there");
        temp.write("mods/disabled/homestead.dll", "");
        temp.write("mods/Homestead/natives.tsv", "");
        assert_eq!(layout(), None, "it is turned off");
        temp.write("mods/homestead.dll", "");
        assert_eq!(layout(), Some(Layout::Alone));
        for place in ["vise_core.dll", "mods/vise_core.dll", "native/vise_core.dll"] {
            let core = temp.write(place, "");
            assert_eq!(layout(), None, "{place} is only part of VISE");
            std::fs::remove_file(core).unwrap();
        }
        for name in ["native/vise_core.dll", "native/ViceHook.dll", "native/xinput1_4.dll", "mods/xinput1_4.dll"] {
            temp.write(name, "");
        }
        assert_eq!(layout(), Some(Layout::Bridge));
        assert_eq!(super::layout(None, &dirs), None);
        assert_eq!(super::layout(Some(&native), &[]), None);
    }

    #[test]
    fn it_is_found_in_a_later_folder() {
        let temp = Temp::new("homestead-later-folder");
        temp.write("named/other.dll", "");
        temp.write("mods/homestead.dll", "");
        temp.write("mods/Homestead/natives.tsv", "");
        let (native, dirs) = (temp.0.join("native"), [temp.0.join("named"), temp.0.join("mods")]);
        assert_eq!(home(&dirs), Some(&dirs[1]));
        assert_eq!(layout(Some(&native), &dirs), Some(Layout::Alone));
    }

    #[test]
    fn its_log_speaks_for_this_process_and_any_version() {
        let of = |text: String| says(&text, 21480);
        assert_eq!(of(format!("{START}{FOUND}")), Says::Found);
        assert_eq!(of(format!("{START}{}", FOUND.replace("Xbox Series 1.0.2.1", "PC 1.1"))), Says::Found);
        assert_eq!(says(&format!("{START}{FOUND}"), 2148), Says::Nothing);
        assert_eq!(of(format!("{START}[    0.504] no image of the game's build")), Says::Loaded);
        assert_eq!(of(format!("{FOUND}{START}")), Says::Loaded);
        assert_eq!(of(format!("{START}loaded into process 9\n{FOUND}")), Says::Nothing);
        assert_eq!(of(String::new()), Says::Nothing);
    }

    #[test]
    fn what_its_log_said_before_does_not_count() {
        let temp = Temp::new("homestead-log");
        let mods = temp.0.join("mods");
        let write = |text: &str| temp.write("mods/Homestead/homestead.log", text);
        assert!(Start::before(&mods).look(21480).is_err());
        let old = format!("{START}{FOUND}{START}{FOUND}");
        write(&old);
        let start = Start::before(&mods);
        assert_eq!(start.look(21480).unwrap(), Says::Nothing);
        write(&format!("{old}{START}{FOUND}"));
        assert_eq!(start.look(21480).unwrap(), Says::Found);
        // Begun anew, shorter and longer than it was.
        let of_now = |more: &str| format!("{}{FOUND}{more}", START.replace("21480", "77"));
        write(&of_now(""));
        assert_eq!(start.look(77).unwrap(), Says::Found);
        write(&of_now(&"[    0.600] and so on\r\n".repeat(40)));
        assert_eq!(start.look(77).unwrap(), Says::Found);
    }

    #[test]
    fn the_wait_ends_with_the_word_or_with_the_limit() {
        let temp = Temp::new("homestead-wait");
        let mods = temp.0.join("mods");
        let (start, limit) = (Start::before(&mods), Duration::from_millis(100));
        let timed = |limit| {
            let began = Instant::now();
            (start.wait_for(21480, limit), began.elapsed())
        };
        let (said, took) = timed(limit);
        assert!(said == Says::Nothing && took >= limit, "no log: {took:?}");
        // One that is worded differently costs the wait and nothing else.
        temp.write("mods/Homestead/homestead.log", &format!("{START}[    0.504] the game is at 0x1234\r\n"));
        let (said, took) = timed(limit);
        assert!(said == Says::Loaded && took >= limit, "{took:?}");
        let (said, took) = std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep(limit);
                temp.write("mods/Homestead/homestead.log", &format!("{START}{FOUND}"));
            });
            timed(Duration::from_secs(20))
        });
        assert!(said == Says::Found && took < Duration::from_secs(10), "{took:?}");
    }
}
