//! The game's achievements, kept on this PC.
//!
//! The engine counts how far each of them is and keeps that in a table; what it then sends to the console's online library arrives nowhere here. The
//! one function that puts a new count into the table is looked at on its way in: the achievement's number and its percent. They are kept in the file
//! Tequila keeps them in ([`kept`]), so a player has one list whichever of its two ways the game runs in.
//!
//! What the engine reports in the first minute of all is what the save had already: it is written down and not announced.
//!
//! Only with `LARP_ACHIEVEMENTS=1`, as in Tequila: none of this without it. `LARP_ACHIEVEMENT_TOASTS=on|off`: say it when one is got, or never; without it another program's notices of them
//! come first. `LARP_ACHIEVEMENT_PROGRESS=1`: say a quarter, a half and three quarters too. `LARP_ACHIEVEMENT_VOLUME=0..100`: of the sound (50).
//! (List and rules from Darner, `darner-hle` `achievements.rs`; file, notices and sound from Tequila, `larp-hle` `achievements/`; GPL-3.0-or-later.)
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use larp_loader::callhook::{Regs, hook_entry};

use crate::panels::{self, trophy::{Notice, show}};
use kept::{Entry, Progress};

mod json;
mod kept;
pub(crate) mod page;
pub(crate) mod pause;
mod pictures;
mod sound;

/// `(which, its place in the table, flags)`: the place holds the achievement's number and its percent. Eight registers are saved first.
const COUNTED: usize = 0x220_C530;
const ENTRY: [u8; 12] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53];
const NUMBER: u64 = 0x10;
const PERCENT: u64 = 0x14;

/// How many there are, by number from 1 on, and what each is worth.
const WORTH: [u32; 54] = [
    5, 20, 20, 20, 20, 50, 10, 25, 15, 15, 25, 25, 100, 40, 20, 40, 15, 20, 10, 10, 15, 15, 15, 30, 20, 15, 10, 15, 30, 30, 5, 20, 20, 20, 10, 10, 10,
    10, 40, 10, 20, 20, 5, 5, 5, 5, 5, 5, 5, 5, 20, 15, 15, 15,
];
/// Of these the game does not say how they are come by.
const SECRET: std::ops::RangeInclusive<usize> = 46..=49;

/// Darner's own texts, by language.
static TEXTS: [(&str, &str); 13] = [
    ("en", include_str!("../../../locales/en.json")),
    ("cs", include_str!("../../../locales/cs.json")),
    ("de", include_str!("../../../locales/de.json")),
    ("es", include_str!("../../../locales/es.json")),
    ("fr", include_str!("../../../locales/fr.json")),
    ("it", include_str!("../../../locales/it.json")),
    ("pl", include_str!("../../../locales/pl.json")),
    ("pt", include_str!("../../../locales/pt-BR.json")),
    ("ru", include_str!("../../../locales/ru.json")),
    ("vi", include_str!("../../../locales/vi.json")),
    ("tr", include_str!("../../../locales/tr.json")),
    ("zh", include_str!("../../../locales/zh-CN.json")),
    ("zh-TW", include_str!("../../../locales/zh-TW.json")),
];

/// Other programs that say it when one is got. (Tequila's list.)
const NOTIFIERS: [&std::ffi::CStr; 6] =
    [c"achievements.dll", c"achievements-with-graphics.dll", c"local_achievements.dll", c"vicetrack.dll", c"rage9_ach_notifier.dll", c"meritline.dll"];

/// From so much on a trophy is a golden one. (As in the launcher.)
const RICH: u32 = 50;

/// What is said of them, and how loud.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Notices {
    /// `None`: unless another program does it.
    say: Option<bool>,
    steps: bool,
    volume: u8,
}

impl Notices {
    fn of(toasts: Option<&str>, progress: Option<&str>, volume: Option<&str>) -> Notices {
        Notices {
            say: match toasts {
                Some("off" | "0") => Some(false),
                Some("on" | "1") => Some(true),
                _ => None,
            },
            steps: progress == Some("1"),
            volume: volume.and_then(|v| v.parse().ok()).unwrap_or(50).min(100),
        }
    }

    fn from_env() -> Notices {
        let of = |name| std::env::var(name).ok();
        Notices::of(of("LARP_ACHIEVEMENT_TOASTS").as_deref(), of("LARP_ACHIEVEMENT_PROGRESS").as_deref(), of("LARP_ACHIEVEMENT_VOLUME").as_deref())
    }

    fn says(self) -> bool {
        self.say.unwrap_or_else(|| {
            // SAFETY: names with their ends; nothing of theirs is kept.
            !NOTIFIERS.iter().any(|name| unsafe { !windows_sys::Win32::System::LibraryLoader::GetModuleHandleA(name.as_ptr().cast()).is_null() })
        })
    }
}

/// Something the menu keeps of its own about them: the pinned ones, pictures.
fn beside(name: &str) -> Option<PathBuf> {
    Some(crate::settings::home()?.join("Achievements").join(name))
}

/// The value of `key` in one of the files of texts, which have one text a line.
fn text_in(all: &str, key: &str) -> Option<String> {
    let name = format!("\"{key}\":");
    let value = all.lines().find_map(|line| line.trim_start().strip_prefix(&name))?;
    let value = value.trim().trim_end_matches(',').strip_prefix('"')?.strip_suffix('"')?;
    let (mut text, mut letters) = (String::new(), value.chars());
    while let Some(c) = letters.next() {
        text.push(match c {
            '\\' => match letters.next()? {
                'n' => '\n',
                't' => '\t',
                'u' => char::from_u32(u32::from_str_radix(&letters.by_ref().take(4).collect::<String>(), 16).ok()?)?,
                other => other,
            },
            c => c,
        });
    }
    Some(text)
}

/// The texts in the player's language: the one named, else that of Windows.
fn texts() -> &'static str {
    static TEXT: OnceLock<&str> = OnceLock::new();
    TEXT.get_or_init(|| {
        let named = std::env::var("LARP_LANGUAGE").ok().filter(|tag| !matches!(tag.trim(), "" | "auto" | "system"));
        let tag = named.unwrap_or_else(|| {
            let mut name = [0; 85];
            // SAFETY: room for a name as long as they get.
            let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(name.as_mut_ptr(), name.len() as i32) };
            String::from_utf16_lossy(&name[..(n.max(1) - 1) as usize])
        });
        language(&tag)
    })
}

fn language(tag: &str) -> &'static str {
    let mut parts = tag.trim().split(['-', '_']);
    let first = parts.next().unwrap_or_default();
    // Simplified and Traditional Chinese share the `zh` prefix, so the region decides.
    let traditional = first.eq_ignore_ascii_case("zh")
        && parts.any(|p| ["tw", "hk", "mo", "hant"].iter().any(|t| p.eq_ignore_ascii_case(t)));
    let wanted = if traditional { "zh-TW" } else { first };
    TEXTS.iter().find(|(name, _)| name.eq_ignore_ascii_case(wanted)).unwrap_or(&TEXTS[0]).1
}

pub(crate) fn text(key: &str) -> String {
    text_in(texts(), key).or_else(|| text_in(TEXTS[0].1, key)).unwrap_or_else(|| key.to_owned())
}

/// Says on the picture how hard keys press the triggers when one of the player's keys has changed that.
pub(crate) fn tell_of_steps() {
    use tequila_input::strength;
    strength::on_step(|lt, rt| {
        let line = text("look.strength.note").replace("{0}", &strength::shown(lt)).replace("{1}", &strength::shown(rt));
        panels::notice(text("look.section.key_strength"), line);
    });
}

/// One as a player reads of it.
// (For a menu to show: the page has its own view of them so far.)
#[allow(dead_code)]
pub(crate) struct Shown {
    pub(crate) name: String,
    pub(crate) about: String,
    pub(crate) state: String,
}

static ON: OnceLock<Sender<(u32, u32)>> = OnceLock::new();
static NOW: Mutex<Option<Progress>> = Mutex::new(None);

/// Whether they are kept in this run.
fn kept() -> bool {
    ON.get().is_some()
}

fn progress() -> Progress {
    NOW.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default()
}

/// All of them as they are; none if they are not kept.
// (As [`Shown`].)
#[allow(dead_code)]
pub(crate) fn shown() -> Vec<Shown> {
    let now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(progress) = &*now else { return Vec::new() };
    let of = |(i, e): (usize, &Entry)| {
        let about = text(&format!("achievements.{:02}.desc", i + 1));
        Shown {
            name: text(&format!("achievements.{:02}.name", i + 1)),
            about: if SECRET.contains(&(i + 1)) { text("achievements.secret").replace("{0}", &about) } else { about },
            state: match e {
                e if e.is_got() => format!("{}, {} G", text("achievements.hub.unlocked_one"), WORTH[i]),
                Entry { percent, .. } => format!("{percent} %, {} G", WORTH[i]),
            },
        }
    };
    progress.all.iter().enumerate().map(of).collect()
}

/// # Safety
/// `regs` are the registers the engine's function was called with.
unsafe extern "C" fn counted(regs: *mut Regs) {
    // SAFETY: by contract; the second argument is the achievement's place, whose percent the function itself reads first of all.
    let (number, percent) = unsafe {
        let place = (*regs).rdx;
        (((place + NUMBER) as *const u32).read(), ((place + PERCENT) as *const u32).read())
    };
    // (Files and panels are not for the engine's thread to wait for.)
    if let Some(on) = ON.get() {
        let _ = on.send((number, percent));
    }
}

/// What a thread of ours keeps between one report and the next.
struct Listener {
    file: PathBuf,
    notices: Notices,
    /// The player's own sounds for it, in place of ours.
    sounds: [PathBuf; 2],
    /// When the first report came, if what the save had already is still being told.
    first: Option<Instant>,
}

/// So long it is told.
const QUIET: Duration = Duration::from_secs(60);

/// What a report changed.
#[derive(Debug, PartialEq)]
enum News {
    Nothing,
    /// Another percent, which is no news to the player.
    Kept,
    /// It passed a quarter, a half or three quarters.
    Step,
    Got { all: bool },
}

impl Listener {
    fn listen(mut self, says: std::sync::mpsc::Receiver<(u32, u32)>) {
        loop {
            // (The minute ends without a report, too: that is written down, or the next start would have another one.)
            let ends = self.first.map(|first| (first + QUIET).saturating_duration_since(Instant::now()));
            let report = match ends {
                Some(left) => match says.recv_timeout(left) {
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    report => report.ok(),
                },
                None => match says.recv() {
                    Ok(report) => Some(report),
                    Err(_) => return,
                },
            };
            self.quiet_ends();
            if let Some((number, percent)) = report {
                self.heard(number, percent);
            }
        }
    }

    fn quiet_ends(&mut self) {
        if self.first.is_none_or(|first| first.elapsed() < QUIET) {
            return;
        }
        self.first = None;
        if let Some(progress) = &mut *NOW.lock().unwrap_or_else(PoisonError::into_inner) {
            progress.seeded = true;
            self.write(progress);
        }
    }

    fn write(&self, progress: &Progress) {
        if let Err(e) = progress.write(&self.file) {
            tracing::warn!("achievements: not kept in {}: {e}", self.file.display());
        }
    }

    /// Plays it; `rich`: the one of the few worth most.
    fn sound(&self, rich: bool) -> impl FnOnce() + Send + 'static {
        let (volume, own) = (self.notices.volume, self.sounds.clone());
        move || sound::play(rich, volume, &own.each_ref().map(PathBuf::as_path))
    }

    /// The game said something of one of them.
    fn heard(&mut self, number: u32, percent: u32) {
        let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(progress) = &mut *now else { return };
        if !progress.seeded {
            self.first.get_or_insert_with(Instant::now);
        }
        let news = progress.apply(number, percent, seconds());
        if news == News::Nothing {
            return;
        }
        tracing::info!("achievements: {number} is at {percent} %");
        self.write(progress);
        let quiet = !progress.seeded;
        drop(now);
        panels::page_changed();
        if quiet || !self.notices.says() {
            return;
        }
        let name = || text(&format!("achievements.{number:02}.name"));
        let about = || text(&format!("achievements.{number:02}.desc"));
        match news {
            News::Got { all } => {
                let worth = WORTH[number as usize - 1];
                let (heading, unit) = (text("achievements.unlocked"), "G".to_owned());
                show(Notice { heading: heading.clone(), name: name(), about: about(), worth: worth.to_string(), unit, rich: worth >= RICH }, self.sound(worth >= RICH));
                if all {
                    let name = "King of Leonida".to_owned();
                    show(Notice { heading, name, about: String::new(), worth: "100".into(), unit: "%".into(), rich: true }, self.sound(true));
                }
            }
            News::Step if self.notices.steps => {
                let secret = SECRET.contains(&(number as usize));
                let (name, about) = if secret { ("Secret trophy".to_owned(), String::new()) } else { (name(), about()) };
                show(Notice { heading: text("achievements.title"), name, about, worth: percent.to_string(), unit: "%".into(), rich: false }, || ());
            }
            _ => {}
        }
    }
}

fn seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The player wants them kept.
pub(crate) fn wanted() -> bool {
    std::env::var("LARP_ACHIEVEMENTS").is_ok_and(|v| v.trim() == "1")
}

/// Begins to listen. Without it the game runs as well.
///
/// # Safety
/// The program of this build ([`crate::title::BUILD`]) is mapped at `base` and nothing of it runs yet.
/// `storage`: the folder of the game's own files, beside which Tequila has the file.
pub(crate) unsafe fn install(base: usize, storage: &Path) {
    if !wanted() {
        return tracing::info!("achievements: none are kept (LARP_ACHIEVEMENTS=1 keeps them)");
    }
    let begin = || -> Result<PathBuf, String> {
        let file = storage.with_file_name("achievements.json");
        let progress = Progress::read(&file)?;
        let (say, says) = channel();
        let folder = storage.parent().unwrap_or(storage);
        let sounds = [folder, folder.parent().unwrap_or(folder)].map(|folder| folder.join("achievement-sound.wav"));
        let listener = Listener { file: file.clone(), notices: Notices::from_env(), sounds, first: None };
        std::thread::Builder::new().name("pc-achievements".into()).spawn(|| listener.listen(says)).map_err(|e| e.to_string())?;
        // SAFETY: by contract; the bytes are compared, and are whole instructions that name no place.
        unsafe { hook_entry(base + COUNTED, &ENTRY, counted) }.map_err(|e| e.to_string())?;
        let _ = ON.set(say);
        *NOW.lock().unwrap_or_else(PoisonError::into_inner) = Some(progress);
        Ok(file)
    };
    match begin() {
        Ok(file) => tracing::info!("achievements: kept in {}", file.display()),
        Err(why) => tracing::warn!("achievements: none are kept: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_are_as_they_are_asked_for() {
        assert_eq!(Notices::of(None, None, None), Notices { say: None, steps: false, volume: 50 });
        assert_eq!(Notices::of(Some("off"), Some("1"), Some("200")), Notices { say: Some(false), steps: true, volume: 100 });
        assert_eq!(Notices::of(Some("1"), Some("0"), Some("0")), Notices { say: Some(true), steps: false, volume: 0 });
        assert!(Notices::of(None, None, None).says(), "none of the others is here");
        assert!(!Notices::of(Some("0"), None, None).says());
    }

    #[test]
    fn every_one_has_its_texts_in_every_language() {
        assert_eq!(WORTH.iter().sum::<u32>(), 1000);
        for (tag, all) in TEXTS {
            for key in (1..=WORTH.len()).flat_map(|n| [format!("achievements.{n:02}.name"), format!("achievements.{n:02}.desc")]) {
                assert!(text_in(all, &key).is_some_and(|t| !t.is_empty()), "{tag}: {key}");
            }
            for key in ["achievements.unlocked", "achievements.unlocked.line", "achievements.title", "achievements.hub.unlocked_one", "achievements.secret"] {
                assert!(text_in(all, key).is_some(), "{tag}: {key}");
            }
        }
        assert!(std::ptr::eq(language("pt-BR"), TEXTS[7].1) && std::ptr::eq(language("xx"), TEXTS[0].1));
        // The rows of the pause menu are read from here too.
        assert_eq!(text_in(language("tr-TR"), "exit_game.row").as_deref(), Some("Oyundan çık"));
        assert_eq!(text_in(language("zh-CN"), "exit_game.row").as_deref(), Some("退出游戏"));
        assert_eq!(text_in(language("zh-Hans"), "exit_game.row").as_deref(), Some("退出游戏"));
        assert_eq!(text_in(language("zh-TW"), "exit_game.row").as_deref(), Some("結束遊戲"));
        assert!(std::ptr::eq(language("zh-HK"), language("zh-TW")));
        assert!(std::ptr::eq(language("zh-Hant-TW"), language("zh-TW")));
        assert!(!std::ptr::eq(language("zh-CN"), language("zh-TW")));
        assert_eq!(text_in(r#"  "a": "x \"y\" \u00e9\\","#, "a").as_deref(), Some(r#"x "y" é\"#));
    }

    #[test]
    fn number_and_percent_are_read_from_the_place() {
        let place: [u32; 10] = [0, 0, 0, 0, 12, 40, 0, 0, 0, 0];
        let (say, says) = channel();
        ON.set(say).unwrap();
        // SAFETY: plain numbers.
        let mut regs: Regs = unsafe { std::mem::zeroed() };
        regs.rdx = place.as_ptr() as u64;
        // SAFETY: a place as the engine has them.
        unsafe { counted(&mut regs) };
        assert_eq!(says.try_recv(), Ok((12, 40)));
    }
}
