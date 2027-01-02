//! Windows' own HDR, switched on for a game that is to show it (`hdr` in `settings.ini`, `LARP_HDR`), and off again when the game ends.
//! `LARP_HDR_AUTO=0` leaves the switch alone.
//!
//! Windows has a switch for each monitor. The one the game's window comes up on is turned at the start, before anybody asks whether there is a
//! screen in HDR, and only if the monitor can show it and it is off. At the end it goes back; one that was on already is left alone.
//!
//! Which monitor it was stands in `hdr-switched-on.txt` beside `settings.ini` for as long as that lasts. A game that was killed leaves the note
//! behind, and the next start of either version does what is left to do.
//!
//! From LarpSandwich Native by MochaMishu (`hustler-pc/src/system/hdr.rs` and `hustler-screens`, GPL-3.0-or-later), itself after larp-more-better's
//! `hdrauto.rs` and RHI's HDR Auto-Toggle by RankFTW. Different here: both versions share it, and a thread made at the start does the switching back,
//! so that whoever ends the game, a crash too, needs no memory for it and waits only so long.
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::*};
use std::thread::Thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
mod screens;
#[cfg(windows)]
pub use screens::Windows;

/// How a monitor's switch stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    /// The monitor can show HDR, and nothing forbids it.
    pub can: bool,
    pub on: bool,
}

/// The monitors, each by the name Windows keeps for it.
pub trait Monitors {
    /// The one the game's window comes up on.
    fn games(&self) -> Option<String>;
    /// Nothing: it is not there, or Windows does not say.
    fn switch(&self, monitor: &str) -> Option<Switch>;
    fn turn(&self, monitor: &str, on: bool) -> bool;
    /// Until pictures in HDR can be shown on it, or for so long. Whether they can.
    fn wait(&self, monitor: &str, at_most: Duration) -> bool;
}

/// Whether `LARP_HDR_AUTO` says that Windows' switch is the player's alone.
pub fn left_alone(by_itself: Option<&str>) -> bool {
    by_itself.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// At the start, once the settings are read and before anybody asks for a screen in HDR. `wanted`: the game is to show HDR. `screen`: the one its
/// window comes up on, by Windows' short name; none: the main one. `settings`: `settings.ini`, which the note lies beside.
#[cfg(windows)]
pub fn begin(settings: &Path, wanted: bool, screen: Option<String>) {
    let note = settings.with_file_name("hdr-switched-on.txt");
    let wanted = wanted && !left_alone(std::env::var("LARP_HDR_AUTO").ok().as_deref());
    let all = Windows::on(screen);
    if let Some(monitor) = switch_on(&all, &note, wanted) {
        BACK.ready(move || switch_off(&all, &monitor, &note));
    }
}

/// At the end, however the game ends: a second time, or with nothing to turn back, it does nothing. (Without a word if Windows takes longer than
/// this waits: a log line needs memory, and the note is still there for the next start.)
pub fn end() {
    BACK.now(Duration::from_secs(3));
}

/// The monitor whose switch is ours to turn back.
fn switch_on(all: &impl Monitors, note: &Path, wanted: bool) -> Option<String> {
    let monitor = if wanted { all.games() } else { None };
    if let Some(left) = fs::read_to_string(note).ok().map(|text| text.trim().to_owned()).filter(|name| !name.is_empty()) {
        if monitor.as_ref() == Some(&left) && all.switch(&left).is_some_and(|s| s.on) {
            tracing::info!("HDR: Windows still has it on from the last time the game ran; it goes off when this one ends");
            return monitor;
        }
        tracing::info!("HDR: the last time the game ran it could not switch Windows' HDR off again; that is made up for");
        switch_off(all, &left, note);
    }
    if !wanted {
        return None;
    }
    let Some((monitor, switch)) = monitor.and_then(|m| all.switch(&m).map(|s| (m, s))) else {
        tracing::warn!("HDR: Windows does not say how its switch for it stands; it is left alone");
        return None;
    };
    match switch {
        Switch { on: true, .. } => return None,
        Switch { can: false, .. } => {
            tracing::info!("HDR: this screen cannot show it, or Windows does not allow it");
            return None;
        }
        _ => {}
    }
    // (First the note: whatever happens from here on, somebody knows.)
    if let Err(e) = fs::write(note, &monitor) {
        tracing::warn!("HDR: {}: {e}; if the game is killed nobody switches it off again", note.display());
    }
    if !all.turn(&monitor, true) {
        tracing::warn!("HDR: Windows did not let us switch it on");
        let _ = fs::remove_file(note);
        return None;
    }
    let there = all.wait(&monitor, Duration::from_secs(5));
    let yet = if there { "" } else { "; the screen does not show it yet" };
    tracing::info!("HDR: switched on in Windows until the game ends (LARP_HDR_AUTO=0 leaves the switch alone){yet}");
    Some(monitor)
}

/// The note stays if it could not be done.
fn switch_off(all: &impl Monitors, monitor: &str, note: &Path) {
    match all.switch(monitor) {
        None => return tracing::warn!("HDR: the monitor it was switched on for is not there; it is switched off when the game starts with it again"),
        Some(Switch { on: true, .. }) if !all.turn(monitor, false) => return tracing::warn!("HDR: Windows did not let us switch it off again"),
        Some(Switch { on: true, .. }) => tracing::info!("HDR: switched off in Windows again"),
        // (The player was faster.)
        Some(_) => {}
    }
    let _ = fs::remove_file(note);
}

/// What is to be done once at the end, by a thread that waits for it: whoever ends the game may hold the heap or have crashed.
struct Back {
    state: AtomicU8,
    thread: OnceLock<Thread>,
}

static BACK: Back = Back::new();

const NOTHING: u8 = 0;
const WAITS: u8 = 1;
const ASKED: u8 = 2;
const DONE: u8 = 3;

impl Back {
    const fn new() -> Back {
        Back { state: AtomicU8::new(NOTHING), thread: OnceLock::new() }
    }

    /// `f` is what is to be done. Once.
    fn ready(&'static self, f: impl FnOnce() + Send + 'static) -> bool {
        let wait = move || {
            while self.state.load(Acquire) != ASKED {
                std::thread::park();
            }
            f();
            self.state.store(DONE, Release);
        };
        let made = std::thread::Builder::new().name("hdr-back".into()).spawn(wait);
        let there = made.is_ok_and(|thread| self.thread.set(thread.thread().clone()).is_ok());
        if there {
            self.state.store(WAITS, Release);
        }
        there
    }

    /// Has it done now, and waits for that so long at the most. Whether nothing is left to do.
    fn now(&self, at_most: Duration) -> bool {
        if self.state.compare_exchange(WAITS, ASKED, AcqRel, Acquire).is_ok()
            && let Some(thread) = self.thread.get()
        {
            thread.unpark();
        }
        let began = Instant::now();
        while self.state.load(Acquire) == ASKED {
            if began.elapsed() >= at_most {
                return false;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicU32;

    use super::*;

    /// Monitors that are not there: the game's is the first one.
    struct Made {
        all: RefCell<Vec<(&'static str, Switch)>>,
        turned: RefCell<Vec<(String, bool)>>,
        obeys: bool,
    }

    impl Made {
        fn new(all: &[(&'static str, bool, bool)]) -> Made {
            let all = all.iter().map(|&(name, can, on)| (name, Switch { can, on })).collect();
            Made { all: RefCell::new(all), turned: RefCell::default(), obeys: true }
        }

        /// What was turned since the last time.
        fn turned(&self) -> Vec<(String, bool)> {
            self.turned.take()
        }
    }

    impl Monitors for Made {
        fn games(&self) -> Option<String> {
            self.all.borrow().first().map(|m| m.0.into())
        }

        fn switch(&self, monitor: &str) -> Option<Switch> {
            self.all.borrow().iter().find(|m| m.0 == monitor).map(|m| m.1)
        }

        fn turn(&self, monitor: &str, on: bool) -> bool {
            self.turned.borrow_mut().push((monitor.into(), on));
            if self.obeys {
                self.all.borrow_mut().iter_mut().find(|m| m.0 == monitor).unwrap().1.on = on;
            }
            self.obeys
        }

        fn wait(&self, monitor: &str, _: Duration) -> bool {
            self.switch(monitor).unwrap().on
        }
    }

    /// A place for a note, by itself for each test.
    fn note(test: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("larp-hdr-{test}-{}.txt", std::process::id()));
        let _ = fs::remove_file(&path);
        path
    }

    #[test]
    fn it_goes_on_for_the_game_and_off_again_after_it() {
        let (all, note) = (Made::new(&[("A", true, false), ("B", true, false)]), note("usual"));
        let monitor = switch_on(&all, &note, true).expect("ours to turn back");
        assert_eq!(all.turned(), [("A".into(), true)]);
        assert_eq!(fs::read_to_string(&note).unwrap(), "A");
        switch_off(&all, &monitor, &note);
        assert_eq!(all.turned(), [("A".into(), false)]);
        assert!(!note.exists());
    }

    #[test]
    fn a_player_who_switched_it_off_meanwhile_is_not_overruled() {
        let (all, note) = (Made::new(&[("A", true, false)]), note("faster"));
        let monitor = switch_on(&all, &note, true).expect("ours to turn back");
        all.all.borrow_mut()[0].1.on = false;
        all.turned();
        switch_off(&all, &monitor, &note);
        assert!(all.turned().is_empty() && !note.exists());
    }

    #[test]
    fn what_is_not_ours_is_left_alone() {
        let note = note("left-alone");
        // On already; cannot show it; the game is not for HDR; no monitor.
        for (all, wanted) in [(vec![("A", true, true)], true), (vec![("A", false, false)], true), (vec![("A", true, false)], false), (vec![], true)] {
            let all = Made::new(&all);
            assert_eq!(switch_on(&all, &note, wanted), None);
            assert!(all.turned().is_empty() && !note.exists());
        }
    }

    #[test]
    fn nothing_is_to_be_turned_back_if_windows_said_no() {
        let (mut all, note) = (Made::new(&[("A", true, false)]), note("refused"));
        all.obeys = false;
        assert_eq!(switch_on(&all, &note, true), None);
        assert_eq!(all.turned(), [("A".into(), true)]);
        assert!(!note.exists());
    }

    #[test]
    fn after_a_kill_the_next_start_turns_it_back() {
        let note = note("killed");
        // The next one is for HDR as well: it stays on, and goes off after that one.
        let all = Made::new(&[("A", true, true)]);
        fs::write(&note, "A\r\n").unwrap();
        assert_eq!(switch_on(&all, &note, true).as_deref(), Some("A"));
        assert!(all.turned().is_empty() && note.exists());
        // The next one is not, or is to leave the switch alone.
        assert_eq!(switch_on(&all, &note, false), None);
        assert_eq!(all.turned(), [("A".into(), false)]);
        assert!(!note.exists());
        // Meanwhile another monitor is the game's.
        let all = Made::new(&[("B", true, false), ("A", true, true)]);
        fs::write(&note, "A").unwrap();
        assert_eq!(switch_on(&all, &note, true).as_deref(), Some("B"));
        assert_eq!(all.turned(), [("A".into(), false), ("B".into(), true)]);
        assert_eq!(fs::read_to_string(&note).unwrap(), "B");
        // The monitor is not plugged in: the note waits for it.
        let all = Made::new(&[]);
        assert_eq!(switch_on(&all, &note, false), None);
        assert!(note.exists());
        fs::remove_file(&note).unwrap();
    }

    #[test]
    fn only_a_no_leaves_the_switch_alone() {
        assert_eq!([None, Some("1"), Some("on"), Some("")].map(left_alone), [false; 4]);
        assert_eq!(["0", " Off ", "false", "no"].map(|v| left_alone(Some(v))), [true; 4]);
    }

    #[test]
    fn it_is_turned_back_once_whoever_ends_the_game() {
        static BACK: Back = Back::new();
        static TIMES: AtomicU32 = AtomicU32::new(0);
        assert!(BACK.now(Duration::ZERO), "nothing to turn back is no wait");
        assert!(BACK.ready(|| {
            TIMES.fetch_add(1, SeqCst);
        }));
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(TIMES.load(SeqCst), 0, "not before the end");
        let ends: Vec<_> = (0..4).map(|_| std::thread::spawn(|| BACK.now(Duration::from_secs(5)))).collect();
        assert!(ends.into_iter().all(|end| end.join().unwrap()));
        assert_eq!(TIMES.load(SeqCst), 1);
    }

    #[test]
    fn a_driver_that_never_comes_back_does_not_hold_the_end_up() {
        static BACK: Back = Back::new();
        assert!(BACK.ready(|| std::thread::sleep(Duration::from_secs(20))));
        let began = Instant::now();
        assert!(!BACK.now(Duration::from_millis(100)));
        assert!(began.elapsed() < Duration::from_secs(5));
    }

    /// (Only questions: nothing is switched.)
    #[cfg(windows)]
    #[test]
    fn windows_knows_the_main_monitor_and_its_switch() {
        let Some(monitor) = Windows::on(None).games() else { return println!("no screen here") };
        assert!(monitor.starts_with(r"\\?\"), "{monitor}");
        println!("{:?}", Windows::on(None).switch(&monitor).expect("Windows says how it stands"));
        assert_eq!(Windows::on(None).switch("no such monitor"), None);
        assert_eq!(Windows::on(Some(r"\\.\DISPLAY99".into())).games(), None);
    }
}
