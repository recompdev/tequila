//! Who plays: the native version's player profiles, each with saves of their own (F1, Profile).
//!
//! The native version keeps them in `profiles.txt` in the title's data folder and plays the one `LARP_PROFILE` names,
//! or the first (`native/crates/tequila-pc/src/player`). It never asks, so Play does where there is more than one.

use std::{io, path::Path};

/// Names the profile that plays.
pub const VARIABLE: &str = "LARP_PROFILE";
/// The first profile: the data folder itself, with the saves the classic version has too.
pub const FIRST: &str = "main";
/// As many as the native version has.
const MOST: usize = 8;
const NAME_CHARS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    pub id: String,
    pub name: String,
}

/// `main`, `p2`, ...: what the native version gives out, and takes for a folder's name.
fn valid_id(id: &str) -> bool {
    id == FIRST || (id.len() <= 4 && id.strip_prefix('p').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
}

/// The list as the native version reads it (`player/profiles.rs`): a player it does not know would be played as the first.
fn parse(text: &str) -> Vec<Player> {
    let mut players: Vec<Player> = Vec::new();
    for line in text.lines() {
        let mut parts = line.splitn(3, '\t');
        let (Some(id), Some(_colour), Some(name)) = (parts.next(), parts.next(), parts.next()) else { continue };
        let id = id.trim();
        let name: String = name.chars().filter(|c| !c.is_control()).collect();
        let name: String = name.trim().chars().take(NAME_CHARS).collect();
        let name = name.trim();
        if name.is_empty() || !valid_id(id) || players.len() >= MOST || players.iter().any(|p| p.id == id) {
            continue;
        }
        players.push(Player { id: id.into(), name: name.into() });
    }
    match players.iter().position(|p| p.id == FIRST) {
        Some(at) => players[..=at].rotate_right(1),
        None => players.insert(0, Player { id: FIRST.into(), name: "Player 1".into() }),
    }
    players
}

/// The players there are with this data folder, the first one first.
pub fn load(data_dir: &Path) -> io::Result<Vec<Player>> {
    match std::fs::read_to_string(data_dir.join(crate::saves::TITLE).join("profiles.txt")) {
        Ok(text) => Ok(parse(&text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(parse("")),
        Err(e) => Err(e),
    }
}

/// Whether this start has to ask: nobody was named (`named`: `LARP_PROFILE`), and there is a choice.
pub fn asks(named: Option<&str>, players: &[Player]) -> bool {
    named.is_none_or(|id| id.trim().is_empty()) && players.len() > 1
}

/// Asks who plays, off the main thread, until somebody answers or `gone` says that nobody needs to know any more.
/// `None`: the player closed the question.
#[cfg(windows)]
pub fn ask<'a>(players: &'a [Player], gone: &dyn Fn() -> bool) -> Result<Option<&'a Player>, String> {
    const FIRST_BUTTON: i32 = 100;
    // (An `&` alone would underline the letter behind it.)
    let names: Vec<_> = players.iter().map(|p| p.name.replace('&', "&&")).collect();
    let pressed = dialog::ask("TEQUILA", "Who's playing?", "Each player has their own game saves.", FIRST_BUTTON, &names, gone)?;
    Ok(usize::try_from(pressed - FIRST_BUTTON).ok().and_then(|at| players.get(at)))
}

#[cfg(target_os = "linux")]
pub fn ask<'a>(players: &'a [Player], gone: &dyn Fn() -> bool) -> Result<Option<&'a Player>, String> {
    let names: Vec<_> = players.iter().map(|p| p.name.clone()).collect();
    let chosen = crate::platform::linux::ask_player(&names, gone)?;
    Ok(chosen.and_then(|at| players.get(at)))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn ask<'a>(_: &'a [Player], _: &dyn Fn() -> bool) -> Result<Option<&'a Player>, String> {
    Err("there is no dialog on this system".into())
}

/// Windows' task dialog, a button for each choice.
#[cfg(windows)]
mod dialog {
    use std::{ffi::c_void, ptr::null};

    use windows::{
        Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW},
        core::{s, w},
    };

    const ALLOW_CANCELLATION: u32 = 0x8;
    const COMMAND_LINKS: u32 = 0x10;
    const CALLBACK_TIMER: u32 = 0x800;
    const CANCEL_BUTTON: u32 = 0x8;
    const CANCEL: usize = 2;
    const TIMER: u32 = 4;
    const CLICK_BUTTON: u32 = 0x400 + 102;

    type Callback = unsafe extern "system" fn(*mut c_void, u32, usize, isize, isize) -> i32;

    #[repr(C, packed)]
    struct Button {
        id: i32,
        text: *const u16,
    }

    /// `TASKDIALOGCONFIG`, which `commctrl.h` packs.
    #[repr(C, packed)]
    struct Config {
        size: u32,
        parent: *mut c_void,
        instance: *mut c_void,
        flags: u32,
        common_buttons: u32,
        title: *const u16,
        main_icon: *const u16,
        instruction: *const u16,
        content: *const u16,
        button_count: u32,
        buttons: *const Button,
        default_button: i32,
        radio_count: u32,
        radios: *const Button,
        default_radio: i32,
        verification: *const u16,
        expanded: *const u16,
        expanded_control: *const u16,
        collapsed_control: *const u16,
        footer_icon: *const u16,
        footer: *const u16,
        callback: Callback,
        data: isize,
        width: u32,
    }
    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(size_of::<Config>() == 160 && size_of::<Button>() == 12);

    type Indirect = unsafe extern "system" fn(*const Config, *mut i32, *mut i32, *mut i32) -> i32;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn PostMessageW(window: *mut c_void, message: u32, wparam: usize, lparam: isize) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    unsafe extern "system" fn told(window: *mut c_void, what: u32, _: usize, _: isize, data: isize) -> i32 {
        if what == TIMER {
            // SAFETY: `ask` passes its reference and is still waiting for the dialog.
            let gone = unsafe { &*(data as *const &dyn Fn() -> bool) };
            if gone() {
                // SAFETY: the dialog's own window.
                unsafe { PostMessageW(window, CLICK_BUTTON, CANCEL, 0) };
            }
        }
        0
    }

    /// The number of the button pressed: `first` for the first choice, 2 if the dialog was closed.
    pub fn ask(title: &str, instruction: &str, content: &str, first: i32, choices: &[String], gone: &dyn Fn() -> bool) -> Result<i32, String> {
        // (Only version 6 of the library has it, which a program gets by its manifest. Asked for among the imports, a
        // program without one, as the tests are, would not start.)
        // SAFETY: a library of Windows' own, and a name in it.
        let entry = unsafe { LoadLibraryW(w!("comctl32.dll")).ok().and_then(|library| GetProcAddress(library, s!("TaskDialogIndirect"))) };
        let entry = entry.ok_or("Windows has no task dialog for this program")?;
        // SAFETY: the function's documented signature.
        let show: Indirect = unsafe { std::mem::transmute(entry) };
        let (title, instruction, content) = (wide(title), wide(instruction), wide(content));
        let texts: Vec<_> = choices.iter().map(|text| wide(text)).collect();
        let buttons: Vec<_> = texts.iter().zip(first..).map(|(text, id)| Button { id, text: text.as_ptr() }).collect();
        let config = Config {
            size: size_of::<Config>() as u32,
            parent: std::ptr::null_mut(),
            instance: std::ptr::null_mut(),
            flags: ALLOW_CANCELLATION | COMMAND_LINKS | CALLBACK_TIMER,
            common_buttons: CANCEL_BUTTON,
            title: title.as_ptr(),
            main_icon: null(),
            instruction: instruction.as_ptr(),
            content: content.as_ptr(),
            button_count: buttons.len() as u32,
            buttons: buttons.as_ptr(),
            default_button: first,
            radio_count: 0,
            radios: null(),
            default_radio: 0,
            verification: null(),
            expanded: null(),
            expanded_control: null(),
            collapsed_control: null(),
            footer_icon: null(),
            footer: null(),
            callback: told,
            data: &raw const gone as isize,
            width: 0,
        };
        let mut pressed = 0;
        // SAFETY: everything the structure points to lives until the dialog is closed, which is when this returns.
        let result = unsafe { show(&config, &mut pressed, std::ptr::null_mut(), std::ptr::null_mut()) };
        if result < 0 { Err(format!("the task dialog failed ({result:#010x})")) } else { Ok(pressed) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(players: &[Player]) -> Vec<&str> {
        players.iter().map(|p| p.id.as_str()).collect()
    }

    #[test]
    fn without_a_list_nobody_is_asked() {
        let data = tempfile::tempdir().unwrap();
        let players = load(data.path()).unwrap();
        assert_eq!(players, [Player { id: FIRST.into(), name: "Player 1".into() }]);
        assert!(!asks(None, &players));
        assert_eq!(std::fs::read_dir(data.path()).unwrap().count(), 0, "looking changes nothing");
    }

    #[test]
    fn a_list_with_two_is_asked_about_unless_one_is_named() {
        let data = tempfile::tempdir().unwrap();
        let title = data.path().join(crate::saves::TITLE);
        std::fs::create_dir(&title).unwrap();
        // (As `profiles::add` writes it.)
        std::fs::write(title.join("profiles.txt"), "main\t0\tPlayer 1\np2\t1\tPlayer 2\n").unwrap();
        let players = load(data.path()).unwrap();
        assert_eq!(ids(&players), [FIRST, "p2"]);
        assert_eq!(players[1].name, "Player 2");
        assert!(asks(None, &players) && asks(Some(" "), &players));
        assert!(!asks(Some("p2"), &players) && !asks(None, &players[..1]));
    }

    #[test]
    fn a_list_changed_by_hand_is_read_as_the_native_version_reads_it() {
        let players = parse("..\\..\\x\t1\tEvil\np3\t1\t \t\np2\t3\t  Lu\tcia the very long name\nshort\np2\t4\tTwice\np4\t0\tFour\nmain\t9\tMe\n");
        assert_eq!(ids(&players), [FIRST, "p2", "p4"]);
        assert_eq!((players[0].name.as_str(), players[1].name.as_str()), ("Me", "Lucia the very l"));
        let many: String = (2..20).map(|n| format!("p{n}\t0\tN\n")).collect();
        assert_eq!(parse(&format!("main\t0\tMe\n{many}")).len(), MOST);
    }

    /// A program without the manifest of the launcher's has no task dialog; it says so and still runs.
    #[cfg(windows)]
    #[test]
    fn a_question_nobody_needs_answered_closes_itself() {
        let players = parse("main\t0\tMe & you\np2\t1\tPlayer 2\n");
        match ask(&players, &|| true) {
            Ok(answer) => assert_eq!(answer, None),
            Err(why) => assert!(why.contains("task dialog"), "{why}"),
        }
    }
}
