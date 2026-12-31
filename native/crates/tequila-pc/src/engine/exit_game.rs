//! "Exit Game" in the game's own pause menu, which ends the game as closing its window does (`LARP_EXIT_GAME=0`: the menu stays the console's).
//! From larp-more-better (LMB) v0.9.1's `native_pause` and `scriptevents.rs` (`8e9044a`, GPL-3.0-or-later).
//!
//! The menu has the row, its texts and its question already. When it opens, it compares the platform (+0x2356CC2, `mov edx, r14d`) and hands the
//! answer to the setter of the row's visibility (+0x23AD380); here the answer is always yes. Once the player has confirmed, the menu raises the script
//! event `EXIT_GAME`, which a console leaves to its system. The function that takes script events is called through a pointer (+0x62F1010): ours
//! stands there, takes that one event and passes every other on.
//!
//! Where the pause menu has our own "Exit Game" row, which asks the same question ([`crate::achievements::pause`]), the answer is turned back to no
//! ([`show_game_row`]).
//!
//! The pointer, the function behind it, the setter and the call are compared before anything is written: the row only shows if choosing it works.
use std::sync::atomic::{AtomicUsize, Ordering::*};

/// The pointer to the function that takes script events, that function, and how it begins.
const EVENT_SLOT: usize = 0x062f_1010;
const ENTER: usize = 0x027d_d320;
const ENTER_CODE: [u8; 11] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x38, 0x48, 0x8d, 0x7c, 0x24, 0x20];
/// Where an event's state has the hash of its name.
const HASH_AT: usize = 0x20;

/// `mov edx, r14d; call` the setter below: whether the row is there.
const ARGUMENT: usize = 0x0235_6cc2;
const ARGUMENT_CODE: [u8; 8] = [0x44, 0x89, 0xf2, 0xe8, 0xb6, 0x66, 0x05, 0x00];
/// `mov dl, 1; nop`, and the same call.
const ALWAYS: [u8; 8] = [0xb2, 0x01, 0x90, 0xe8, 0xb6, 0x66, 0x05, 0x00];
/// Where in [`ALWAYS`] the answer is.
const ANSWER_AT: usize = 1;
/// `add rcx, 12; mov r8d, "pause_menu"; jmp` to the setter of any such value, which tells the menu.
const SETTER: usize = 0x023a_d380;
const SETTER_CODE: [u8; 15] = [0x48, 0x83, 0xc1, 0x0c, 0x41, 0xb8, 0xd2, 0x6a, 0xc4, 0x01, 0xe9, 0xb1, 0xfe, 0xff, 0xff];

/// The hash of `EXIT_GAME`.
const EXIT_GAME: u32 = 0xf352_993a;

type Enter = unsafe extern "system" fn(*mut u8);
/// The engine's own function for script events.
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
/// Where the answer for the row is, once [`ALWAYS`] is in place.
static ANSWER: AtomicUsize = AtomicUsize::new(0);

/// Whether the event was the player's wish to leave, which then ends the game and does not reach the engine.
fn taken(hash: u32, end: impl FnOnce(&str)) -> bool {
    let ours = hash == EXIT_GAME;
    if ours {
        end("the player chose Exit Game in the pause menu");
    }
    ours
}

unsafe extern "system" fn entered(state: *mut u8) {
    if state.is_null() {
        return;
    }
    // SAFETY: the engine's state of an event, which its own function reads there too.
    let hash = unsafe { state.add(HASH_AT).cast::<u32>().read_unaligned() };
    // (It returns at once, and a second wish changes nothing.)
    if taken(hash, crate::system::end) {
        return;
    }
    let original = ORIGINAL.load(Acquire);
    if original != 0 {
        // SAFETY: the function that was in the pointer's place, with what the engine called us with.
        unsafe { std::mem::transmute::<usize, Enter>(original)(state) };
    }
}

/// Whether a yes to the game's "QUIT GAME?" ends the game: only once [`put`] took the event it raises.
pub(crate) fn answers() -> bool {
    ANSWER.load(Acquire) != 0
}

/// Shows or hides the menu's own "Exit" row from the next time the menu opens. Nothing where [`put`] changed nothing.
pub(crate) fn show_game_row(shown: bool) {
    let at = ANSWER.load(Acquire);
    if at != 0 {
        // SAFETY: the value of `mov dl, imm8`, one byte, which the game reads whole before or after. (Refused when it is so already.)
        let res = unsafe { larp_loader::patch(at, &[u8::from(!shown)], &[u8::from(shown)]) };
        tracing::info!(shown, ok = res.is_ok(), err = ?res.err(), "the engine: Game->Exit row visibility");
    } else {
        tracing::warn!(shown, "the engine: Game->Exit row visibility skipped (ANSWER=0)");
    }
}

/// # Safety
/// `at` can be read as `N` bytes.
unsafe fn is<const N: usize>(at: usize, code: &[u8; N]) -> bool {
    // SAFETY: by contract.
    unsafe { (at as *const [u8; N]).read_unaligned() == *code }
}

/// Both changes, or none.
///
/// # Safety
/// A program as large as this build's is mapped at `base` and nothing of it runs yet.
unsafe fn put(base: usize) -> Result<(), String> {
    let enter = base + ENTER;
    // SAFETY: by contract; all of these are in the program.
    let differs = unsafe {
        [
            ("the pointer for script events", !is(base + EVENT_SLOT, &enter.to_le_bytes())),
            ("the function for script events", !is(enter, &ENTER_CODE)),
            ("the setter of the row", !is(base + SETTER, &SETTER_CODE)),
            ("the menu's question for the platform", !is(base + ARGUMENT, &ARGUMENT_CODE)),
        ]
    };
    if let Some((what, _)) = differs.iter().find(|(_, differs)| *differs) {
        return Err(format!("{what} is not as in this build"));
    }
    ORIGINAL.store(enter, Release);
    let (theirs, ours) = (enter.to_le_bytes(), (entered as *const () as usize).to_le_bytes());
    // SAFETY: the bytes were compared, and nothing runs yet.
    unsafe {
        larp_loader::patch(base + EVENT_SLOT, &theirs, &ours).map_err(|e| format!("the pointer for script events: {e}"))?;
        if let Err(e) = larp_loader::patch(base + ARGUMENT, &ARGUMENT_CODE, &ALWAYS) {
            // (Left there, ours would only pass events on.)
            let _ = larp_loader::patch(base + EVENT_SLOT, &ours, &theirs);
            return Err(format!("the menu's question for the platform: {e}"));
        }
    }
    ANSWER.store(base + ARGUMENT + ANSWER_AT, Release);
    Ok(())
}

/// Returns true only if the plugin loader has actually loaded NativeQuit.asi.
pub(crate) fn native_quit_installed() -> bool {
    // SAFETY: querying a loaded module by its basename does not alter process state.
    !unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(windows_sys::w!("NativeQuit.asi")) }.is_null()
}

pub(crate) fn exit_wanted_for(value: Option<&str>, has_native_quit: bool) -> bool {
    if let Some(v) = value {
        let trimmed = v.trim();
        if trimmed.eq_ignore_ascii_case("0")
            || trimmed.eq_ignore_ascii_case("off")
            || trimmed.eq_ignore_ascii_case("false")
        {
            return false;
        }
        if trimmed.eq_ignore_ascii_case("1")
            || trimmed.eq_ignore_ascii_case("on")
            || trimmed.eq_ignore_ascii_case("true")
        {
            return true;
        }
    }
    !has_native_quit
}

/// Whether built-in Exit Game rows are wanted: on by default unless `LARP_EXIT_GAME=0`
/// or NativeQuit.asi is loaded (set `LARP_EXIT_GAME=1` to force on).
pub(crate) fn wanted() -> bool {
    exit_wanted_for(std::env::var("LARP_EXIT_GAME").ok().as_deref(), native_quit_installed())
}

/// Without it the menu stays as it is.
///
/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize) {
    let env = std::env::var("LARP_EXIT_GAME").ok();
    let has_nq = native_quit_installed();
    // SAFETY: by contract.
    unsafe { install_if_with_reason(exit_wanted_for(env.as_deref(), has_nq), has_nq, base) };
}

/// # Safety
/// As [`put`].
unsafe fn install_if(wanted: bool, base: usize) {
    // SAFETY: by contract.
    unsafe { install_if_with_reason(wanted, false, base) };
}

/// # Safety
/// As [`put`].
unsafe fn install_if_with_reason(wanted: bool, skipped_for_native_quit: bool, base: usize) {
    if !wanted {
        if skipped_for_native_quit {
            return tracing::info!(
                "the engine: no Exit Game in the pause menu (NativeQuit.asi loaded; set LARP_EXIT_GAME=1 to force)"
            );
        }
        return tracing::info!("the engine: no Exit Game in the pause menu (LARP_EXIT_GAME=0)");
    }
    // SAFETY: by contract.
    match unsafe { put(base) } {
        Ok(()) => tracing::info!("the engine: Exit Game in the pause menu ends the game (LARP_EXIT_GAME=0: no such row)"),
        Err(why) => tracing::warn!("the engine: no Exit Game in the pause menu: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// [`ORIGINAL`] is one for all.
    static ALONE: Mutex<()> = Mutex::new(());

    /// The places of the program; the rest is never touched.
    fn program() -> Vec<u8> {
        let mut image = vec![0u8; EVENT_SLOT + 8];
        let enter = image.as_ptr() as usize + ENTER;
        image[EVENT_SLOT..].copy_from_slice(&enter.to_le_bytes());
        image[ENTER..][..ENTER_CODE.len()].copy_from_slice(&ENTER_CODE);
        image[SETTER..][..SETTER_CODE.len()].copy_from_slice(&SETTER_CODE);
        image[ARGUMENT..][..ARGUMENT_CODE.len()].copy_from_slice(&ARGUMENT_CODE);
        image
    }

    /// The pointer and the call, as they are now.
    fn now(image: &[u8]) -> (usize, [u8; 8]) {
        let base = image.as_ptr() as usize;
        // SAFETY: in the test's own memory.
        unsafe { (((base + EVENT_SLOT) as *const usize).read_unaligned(), ((base + ARGUMENT) as *const [u8; 8]).read_volatile()) }
    }

    fn hash(text: &str) -> u32 {
        let mut h = 0u32;
        for b in text.bytes() {
            h = h.wrapping_add(b.to_ascii_lowercase().into());
            h = h.wrapping_add(h << 10);
            h ^= h >> 6;
        }
        h = h.wrapping_add(h << 3);
        h ^= h >> 11;
        h.wrapping_add(h << 15)
    }

    #[test]
    fn the_numbers_are_those_of_their_names() {
        assert_eq!(hash("EXIT_GAME"), EXIT_GAME);
        assert_eq!(SETTER_CODE[4..6], [0x41, 0xb8]);
        assert_eq!(SETTER_CODE[6..10], hash("pause_menu").to_le_bytes());
    }

    #[test]
    fn only_the_answer_changes_not_the_call() {
        assert_eq!(ALWAYS[..3], [0xb2, 1, 0x90]);
        assert_eq!(ALWAYS[3..], ARGUMENT_CODE[3..]);
        let to = i32::from_le_bytes(ALWAYS[4..].try_into().unwrap());
        assert_eq!((ARGUMENT + 8).wrapping_add_signed(to as isize), SETTER);
    }

    #[test]
    fn it_goes_into_this_build_once() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let image = program();
        let base = image.as_ptr() as usize;
        // SAFETY: the test's own memory, of which nothing runs.
        unsafe { install_if(true, base) };
        let after = (entered as *const () as usize, ALWAYS);
        assert_eq!(now(&image), after);
        assert_eq!(ORIGINAL.load(Acquire), base + ENTER);
        // SAFETY: as above.
        assert!(unsafe { put(base) }.is_err());
        assert_eq!(now(&image), after);
    }

    #[test]
    fn the_games_row_is_hidden_and_shown_by_its_one_byte() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let image = program();
        let base = image.as_ptr() as usize;
        ANSWER.store(0, Release);
        assert!(!answers(), "nobody takes the event yet");
        // SAFETY: the test's own memory, of which nothing runs.
        unsafe { put(base) }.unwrap();
        assert!(answers());
        for (shown, answer) in [(false, 0), (false, 0), (true, 1), (true, 1)] {
            show_game_row(shown);
            let mut expected = ALWAYS;
            expected[ANSWER_AT] = answer;
            assert_eq!(now(&image).1, expected, "{shown}");
        }
        ANSWER.store(0, Release);
    }

    #[test]
    fn switched_off_nothing_is_written() {
        let image = program();
        let before = now(&image);
        for off in ["0", "0 ", "off"] {
            // SAFETY: the test's own memory, of which nothing runs; on Windows variables may change while others are read, and only this test has this one.
            unsafe {
                std::env::set_var("LARP_EXIT_GAME", off);
                install(image.as_ptr() as usize);
                std::env::remove_var("LARP_EXIT_GAME");
            }
            assert_eq!(now(&image), before, "{off:?}");
        }
        assert!(super::super::enabled("LARP_EXIT_GAME"), "it is there unless switched off");
    }

    #[test]
    fn any_other_byte_leaves_the_program_alone() {
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut image = program();
        let places = [(EVENT_SLOT, 8), (ENTER, ENTER_CODE.len()), (SETTER, SETTER_CODE.len()), (ARGUMENT, ARGUMENT_CODE.len())];
        for at in places.into_iter().flat_map(|(at, bytes)| at..at + bytes) {
            image[at] ^= 1;
            let before = now(&image);
            // SAFETY: the test's own memory, of which nothing runs.
            assert!(unsafe { put(image.as_ptr() as usize) }.is_err(), "+{at:#x}");
            assert_eq!(now(&image), before, "+{at:#x}");
            image[at] ^= 1;
        }
    }

    #[test]
    fn only_exit_game_ends_the_game() {
        let mut said = Vec::new();
        assert!(taken(EXIT_GAME, |why| said.push(why.to_owned())));
        assert_eq!(said, ["the player chose Exit Game in the pause menu"]);
        for other in [0, 1, EXIT_GAME - 1, EXIT_GAME + 1, EXIT_GAME ^ 0x8000_0000, hash("pause_menu"), u32::MAX] {
            assert!(!taken(other, |_| panic!("{other:#x} ended the game")));
        }
    }

    #[test]
    fn native_quit_skips_exit_game_unless_forced() {
        assert!(exit_wanted_for(None, false));
        assert!(!exit_wanted_for(None, true));
        assert!(!exit_wanted_for(Some("0"), false));
        assert!(!exit_wanted_for(Some("off"), false));
        assert!(!exit_wanted_for(Some("false"), true));
        assert!(exit_wanted_for(Some("1"), true));
        assert!(exit_wanted_for(Some("on"), true));
        assert!(exit_wanted_for(Some("true"), true));

        // A plugin file on disk alone must not hide either built-in exit row.
        let tmp = std::env::temp_dir().join(format!("tequila_nq_test_{}", std::process::id()));
        let plugins = tmp.join("plugins");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(plugins.join("NativeQuit.asi"), b"not a loaded module").unwrap();
        assert!(!native_quit_installed());
        let _ = std::fs::remove_dir_all(&tmp);

    }

    #[test]
    fn every_other_event_reaches_the_engine() {
        static SEEN: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn theirs(state: *mut u8) {
            SEEN.store(state as usize, Release);
        }
        let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = [0u8; HASH_AT + 4];
        state[HASH_AT..].copy_from_slice(&(EXIT_GAME ^ 1).to_le_bytes());
        ORIGINAL.store(theirs as *const () as usize, Release);
        // SAFETY: an event's state as far as ours reads it.
        unsafe { entered(state.as_mut_ptr()) };
        ORIGINAL.store(0, Release);
        assert_eq!(SEEN.load(Acquire), state.as_ptr() as usize);
    }
}
