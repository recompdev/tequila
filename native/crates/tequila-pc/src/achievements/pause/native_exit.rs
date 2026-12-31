//! Our "Exit Game" row asks the game's own "QUIT GAME?", as "Game" > "Exit" does.
//!
//! What a button does with an input is at +0x2329E60. For a button whose +0x78 is not nought it first hands that hash to +0x230BB90, which looks up the
//! UI flow of the button's page (+0x40) and takes the transition of that name out of the state the flow is in: 1 when it did, 2 when the state has no
//! such transition. "Exit" has `to_game_exit` there. When our row is confirmed, that function is called with the same name and our row's page, and the
//! rest of what the row does (a copy of Settings') is left out but for the click it sounds.
//!
//! The game's "Exit" row is then a second one of the same, and stays hidden. Where the button hook does not go in, our row is not found as this build
//! makes it, or the transition is not there, our row asks Tequila's own question ([`crate::panels::leave`]) and the game's row is shown.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::*};
use std::time::{Duration, Instant};

use super::{BASE, EXIT_LABEL, Scene, TEXT_WIDGET, code, ptr, word};
use crate::engine::{game_exit_answers, show_game_exit_row};

/// What a button does with an input, `(button, context, inputs)`, and its pushes and `sub rsp, 28h`.
const ACTIVATE: usize = 0x0232_9e60;
const ACTIVATE_CODE: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28];
/// Takes a transition of a page's UI flow, `(name, page, inputs)`.
const TRANSITION: usize = 0x0230_bb90;
const TRANSITION_CODE: &str = "56 57 48 83 EC 28 31 C0 41 F6 C0 48 75 07";
/// The class of a button that does something.
pub(super) const BUTTON_ACTION: usize = 0x061b_ed90;
/// The hash of `to_game_exit`, the transition to "QUIT GAME?".
const TO_GAME_EXIT: u32 = 0x1054_8eac;
/// The event a button's click is sounded with.
const CLICK: u32 = 0x6e3c_5c6b;
/// The bits of the inputs that [`TRANSITION`] acts on.
const CONFIRM: u32 = 0x48;
/// What [`TRANSITION`] answers when it did not take it.
const NOT_TAKEN: u32 = 2;
/// Where a button has its page, the objects of what it does (the last of them the click), and the name of its transition.
const PAGE: usize = 0x40;
const ACTIONS: [usize; 3] = [0x60, 0x68, 0x70];
const NAME: usize = 0x78;

type Activate = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
type Transition = unsafe extern "system" fn(*const u32, usize, u32) -> u32;

/// Maximum button-action behaviours remembered on our row.
const MAX_ACTIONS: usize = 4;
/// Suppresses a second action on the same row from firing the transition twice on one press.
const SAME_PRESS: Duration = Duration::from_millis(250);

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HOOKED: AtomicBool = AtomicBool::new(false);
/// The transition was not there once: no longer relied on in this run.
static REFUSED: AtomicBool = AtomicBool::new(false);
/// What our row on the page that is up does (1..=MAX_ACTIONS behaviours), and its label.
static ROWS: [AtomicUsize; MAX_ACTIONS] = [const { AtomicUsize::new(0) }; MAX_ACTIONS];
static ROW_COUNT: AtomicUsize = AtomicUsize::new(0);
static LABEL: AtomicUsize = AtomicUsize::new(0);
static LAST_ASKED: Mutex<Option<Instant>> = Mutex::new(None);
/// The row's actions when Tequila asked instead: the press's other action is not to open Settings behind the question.
static ASKED_ROW: [AtomicUsize; MAX_ACTIONS] = [const { AtomicUsize::new(0) }; MAX_ACTIONS];

/// Hooks the buttons and hides the game's own "Exit" row, which the game asks about before a page of the menu shows ours.
///
/// # Safety
/// As [`super::install`].
pub(super) unsafe fn install(base: usize) {
    if !game_exit_answers() {
        return tracing::warn!("pause menu entries: Exit Game asks Tequila's question: nothing would end the game after the game's own");
    }
    if !code(base + TRANSITION, TRANSITION_CODE) {
        return tracing::warn!("pause menu entries: Exit Game asks Tequila's question: the game's transitions are not as in this build");
    }
    // SAFETY: by contract; `detour` compares the bytes before it writes.
    if let Err(e) = unsafe { larp_loader::detour(base + ACTIVATE, &ACTIVATE_CODE, &[], activated as *const () as usize, &ORIGINAL) } {
        return tracing::warn!("pause menu entries: Exit Game asks Tequila's question: the buttons: {e}");
    }
    HOOKED.store(true, Release);
    tracing::info!("pause menu entries: native QUIT GAME? hooked");
    show_game_exit_row(false);
}

/// Remembers our row's actions on the page that was just read. Without them, the game's row is shown again (from the next time the menu opens).
pub(super) fn arm(scene: &Scene) {
    if !HOOKED.load(Acquire) || REFUSED.load(Acquire) {
        return;
    }
    let row = scene.rows.iter().find(|row| row.label == EXIT_LABEL);
    match row.filter(|r| !r.actions.is_empty() && r.actions.len() <= MAX_ACTIONS && r.text != 0) {
        Some(row) => {
            LABEL.store(row.text, Release);
            for (slot, &action) in ROWS.iter().zip(row.actions.iter().chain(std::iter::repeat(&0))) {
                slot.store(action, Release);
            }
            ROW_COUNT.store(row.actions.len(), Release);
            show_game_exit_row(false);
            let details: Vec<String> = row
                .actions
                .iter()
                .map(|&a| {
                    let page = ptr(a, PAGE).unwrap_or(0);
                    let click = ptr(a, ACTIONS[2]).and_then(|o| word(o, 8)).unwrap_or(0);
                    let name = word(a, NAME).unwrap_or(0);
                    format!("{a:#x}(page={page:#x},ev={click:#x},name={name:#x})")
                })
                .collect();
            tracing::info!(count = row.actions.len(), actions = ?details, "pause menu entries: native_exit armed");
        }
        None => {
            tracing::warn!(
                found_row = row.is_some(),
                action_count = ?row.map(|r| r.actions.len()),
                text = ?row.map(|r| format!("{:#x}", r.text)),
                "pause menu entries: native_exit could not arm; keeping Game->Exit"
            );
            give_up();
        }
    }
}

/// The page that was read is gone.
pub(super) fn disarm() {
    ROW_COUNT.store(0, Release);
    for slot in ROWS.iter().chain(&ASKED_ROW) {
        slot.store(0, Release);
    }
}

/// Whether `button` is the other action of the press Tequila just asked about.
fn same_press_as_asked(button: usize) -> bool {
    button != 0
        && ASKED_ROW.iter().any(|slot| slot.load(Acquire) == button)
        && LAST_ASKED.lock().is_ok_and(|last| last.is_some_and(|t| t.elapsed() < SAME_PRESS))
}

/// Our row cannot ask the game's question: the game's own row has to stay reachable.
pub(super) fn give_up() {
    disarm();
    if HOOKED.load(Acquire) {
        show_game_exit_row(true);
    }
}

fn live_actions() -> ([usize; MAX_ACTIONS], usize) {
    let count = ROW_COUNT.load(Acquire).min(MAX_ACTIONS);
    let mut actions = [0usize; MAX_ACTIONS];
    for (dst, src) in actions.iter_mut().zip(ROWS.iter()).take(count) {
        *dst = src.load(Acquire);
    }
    (actions, count)
}

/// Whether `button` is one of the live behaviours of our row.
fn is_ours(base: usize, button: usize, actions: &[usize], label: usize) -> bool {
    button != 0
        && actions.contains(&button)
        && ptr(button, 0) == Some(base + BUTTON_ACTION)
        && ptr(label, 0) == Some(base + TEXT_WIDGET)
        && word(label, 0x198) == Some(EXIT_LABEL)
}

/// Whether a press on our row is to be left to the game, whose hooked button then asks.
pub(super) fn takes_the_press() -> bool {
    takes(BASE.load(Acquire))
}

fn takes(base: usize) -> bool {
    let (actions, count) = live_actions();
    let label = LABEL.load(Acquire);
    let live = &actions[..count];
    let ok = !live.is_empty() && live.iter().any(|&a| is_ours(base, a, live, label));
    if !ok {
        tracing::info!(
            hooked = HOOKED.load(Acquire),
            refused = REFUSED.load(Acquire),
            count,
            label = format_args!("{label:#x}"),
            "pause menu entries: native_exit not taking press"
        );
    }
    ok
}

/// Our row was confirmed: the game's question, or ours where the game does not take the transition.
///
/// # Safety
/// `button` is the live object of our row, on the thread that runs it; `transition` and `original` are the game's own.
unsafe fn ask(
    button: usize,
    context: usize,
    inputs: usize,
    fourth: usize,
    transition: Transition,
    original: Activate,
    otherwise: impl FnOnce(),
) -> usize {
    super::quit_text::refresh();
    let name = TO_GAME_EXIT;
    // SAFETY: by contract; the function only reads the name and the page.
    if unsafe { transition(&name, ptr(button, PAGE).unwrap_or(0), inputs as u32) } == NOT_TAKEN {
        otherwise();
        return 1;
    }
    // What is left of the row's own is Settings': only its click may happen.
    let fields = [ACTIONS[0], ACTIONS[1], ACTIONS[2], NAME].map(|at| (button + at) as *mut usize);
    // SAFETY: fields of the button, which the game is calling us about.
    let kept = fields.map(|field| unsafe { field.read() });
    let click = if word(kept[2], 8) == Some(CLICK) { kept[2] } else { 0 };
    for (field, value) in fields.into_iter().zip([0, 0, click, 0]) {
        // SAFETY: as above; put back below, before anything else looks.
        unsafe { field.write(value) };
    }
    // SAFETY: by contract.
    unsafe { original(button, context, inputs, fourth) };
    for (field, value) in fields.into_iter().zip(kept) {
        // SAFETY: as above.
        unsafe { field.write(value) };
    }
    1
}

unsafe extern "system" fn activated(button: usize, context: usize, inputs: usize, fourth: usize) -> usize {
    // SAFETY: the detour's copy of the title's function.
    let original = unsafe { std::mem::transmute::<usize, Activate>(ORIGINAL.load(Acquire)) };
    let base = BASE.load(Acquire);
    // SAFETY: the function's bytes were compared before the hook went in.
    let transition = unsafe { std::mem::transmute::<usize, Transition>(base + TRANSITION) };
    // SAFETY: the game is calling us about this button, with these arguments.
    unsafe { confirmed(base, [button, context, inputs, fourth], transition, original, crate::panels::leave::open) }
}

/// [`activated`] with the game's functions, and `instead` to ask Tequila's question.
///
/// # Safety
/// As [`ask`], for any button of the game's.
unsafe fn confirmed(base: usize, [button, context, inputs, fourth]: [usize; 4], transition: Transition, original: Activate, instead: impl FnOnce()) -> usize {
    let (actions, count) = live_actions();
    let label = LABEL.load(Acquire);
    if inputs as u32 & CONFIRM != 0 && same_press_as_asked(button) {
        tracing::info!(button = format_args!("{button:#x}"), "pause menu entries: native_exit ignoring the row's other action after Tequila asked");
        return 1;
    }
    if inputs as u32 & CONFIRM == 0 || REFUSED.load(Acquire) || !is_ours(base, button, &actions[..count], label) {
        // SAFETY: with what it was called with.
        return unsafe { original(button, context, inputs, fourth) };
    }
    let page = ptr(button, PAGE).unwrap_or(0);
    if page == 0 {
        tracing::info!(button = format_args!("{button:#x}"), "pause menu entries: native_exit ignoring action without page");
        return 1;
    }
    if let Ok(mut last) = LAST_ASKED.lock() {
        let now = Instant::now();
        if last.is_some_and(|t| now.saturating_duration_since(t) < SAME_PRESS) {
            tracing::info!(button = format_args!("{button:#x}"), "pause menu entries: native_exit ignoring duplicate action on same press");
            return 1;
        }
        *last = Some(now);
    }
    tracing::info!(button = format_args!("{button:#x}"), page = format_args!("{page:#x}"), "pause menu entries: native_exit asking QUIT GAME?");
    // SAFETY: by contract.
    unsafe {
        ask(button, context, inputs, fourth, transition, original, || {
            tracing::warn!("pause menu entries: the game has no QUIT GAME? here; Tequila asks instead");
            REFUSED.store(true, Release);
            give_up();
            for (slot, action) in ASKED_ROW.iter().zip(actions.into_iter().take(count).chain(std::iter::repeat(0))) {
                slot.store(action, Release);
            }
            instead();
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    thread_local! {
        static ANSWER: Cell<u32> = const { Cell::new(1) };
        static ASKED: Cell<Option<(u32, usize, u32)>> = const { Cell::new(None) };
        static RAN: Cell<Option<[usize; 4]>> = const { Cell::new(None) };
    }

    unsafe extern "system" fn transition(name: *const u32, page: usize, inputs: u32) -> u32 {
        // SAFETY: `ask` hands over a name of its own.
        ASKED.set(Some((unsafe { name.read() }, page, inputs)));
        ANSWER.get()
    }

    /// What our row does is one for all.
    static ALONE: Mutex<()> = Mutex::new(());

    fn alone() -> std::sync::MutexGuard<'static, ()> {
        let guard = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        disarm();
        REFUSED.store(false, Release);
        *LAST_ASKED.lock().unwrap_or_else(|e| e.into_inner()) = None;
        guard
    }

    /// What the button would do while it runs.
    unsafe extern "system" fn original(button: usize, _: usize, _: usize, _: usize) -> usize {
        RAN.set(Some([0x60, 0x68, 0x70, 0x78].map(|at| ptr(button, at).unwrap())));
        1
    }

    /// A button as far as [`ask`] reads it, and whether it had to ask itself.
    fn press(taken: u32, click: &[u32; 4]) -> ([u64; 16], bool) {
        let mut button = [0u64; 16];
        button[PAGE / 8] = 0x1111;
        button[0x60 / 8] = 0x6060;
        button[0x68 / 8] = 0x6868;
        button[0x70 / 8] = click.as_ptr() as u64;
        button[NAME / 8] = 0x7878;
        ANSWER.set(taken);
        RAN.set(None);
        let mut ours = false;
        // SAFETY: the test's own memory and functions.
        let said = unsafe { ask(button.as_mut_ptr() as usize, 2, 8, 4, transition, original, || ours = true) };
        assert_eq!(said, 1, "the press is used up either way");
        (button, ours)
    }

    #[test]
    fn a_confirmed_row_takes_the_way_to_the_question_and_only_clicks() {
        let click = [0, 0, CLICK, 0];
        let (button, ours) = press(1, &click);
        assert_eq!(ASKED.get(), Some((TO_GAME_EXIT, 0x1111, 8)));
        assert_eq!(RAN.get(), Some([0, 0, click.as_ptr() as usize, 0]), "nothing of Settings' happens");
        assert!(!ours);
        assert_eq!([0x60, 0x68, 0x70, 0x78].map(|at| button[at / 8]), [0x6060, 0x6868, click.as_ptr() as u64, 0x7878], "put back");
    }

    #[test]
    fn another_event_than_the_click_is_not_raised() {
        press(1, &[0, 0, CLICK ^ 1, 0]);
        assert_eq!(RAN.get(), Some([0; 4]));
    }

    #[test]
    fn without_the_way_there_tequila_asks_and_the_row_does_nothing_else() {
        let click = [0, 0, CLICK, 0];
        let (button, ours) = press(NOT_TAKEN, &click);
        assert!(ours);
        assert_eq!(RAN.get(), None, "Settings do not open");
        assert_eq!(button[NAME / 8], 0x7878);
    }

    /// The row is a copy of Settings', with two actions that the game runs one after the other on one press.
    #[test]
    fn once_refused_the_rows_second_action_does_not_open_settings() {
        let _alone = alone();
        let base = 0x10_0000;
        let mut label = [0u64; 64];
        label[0] = (base + TEXT_WIDGET) as u64;
        label[0x198 / 8] = u64::from(EXIT_LABEL);
        let mut buttons = [[0u64; 16]; 2];
        for button in &mut buttons {
            button[0] = (base + BUTTON_ACTION) as u64;
            button[PAGE / 8] = 0x1111;
            button[NAME / 8] = 0x7878;
        }
        let [first, second] = buttons.each_mut().map(|button| button.as_mut_ptr() as usize);
        LABEL.store(label.as_ptr() as usize, Release);
        ROWS[0].store(first, Release);
        ROWS[1].store(second, Release);
        ROW_COUNT.store(2, Release);
        let asked = Cell::new(0);
        // SAFETY: the test's own memory and functions.
        let run = |button, inputs| unsafe { confirmed(base, [button, 2, inputs, 4], transition, original, || asked.set(asked.get() + 1)) };
        assert!(takes(base));

        ANSWER.set(NOT_TAKEN);
        RAN.set(None);
        assert_eq!(run(first, 8), 1);
        assert_eq!((asked.get(), RAN.get()), (1, None), "Tequila asks");
        assert_eq!(run(second, 8), 1);
        assert_eq!((asked.get(), RAN.get()), (1, None), "Settings open behind the question");

        assert!(!takes(base), "the next press is Tequila's from the start");
        run(second, 0);
        assert!(RAN.get().is_some(), "what is no press stays the game's");
        disarm();
        RAN.set(None);
        run(second, 8);
        assert!(RAN.get().is_some(), "on another page the memory may be any button's");
        REFUSED.store(false, Release);
    }

    #[test]
    fn the_numbers_are_those_of_their_names() {
        let hash = |text: &str| {
            let mut h = text.bytes().fold(0u32, |h, b| {
                let h = h.wrapping_add(b.into());
                let h = h.wrapping_add(h << 10);
                h ^ h >> 6
            });
            h = h.wrapping_add(h << 3);
            h ^= h >> 11;
            h.wrapping_add(h << 15)
        };
        assert_eq!(hash("to_game_exit"), TO_GAME_EXIT);
    }

    #[test]
    fn only_the_button_of_our_row_is_ours() {
        let base = 0x10_0000;
        let button = [(base + BUTTON_ACTION) as u64];
        let button2 = [(base + BUTTON_ACTION) as u64];
        let mut label = [0u64; 64];
        label[0] = (base + TEXT_WIDGET) as u64;
        label[0x198 / 8] = u64::from(EXIT_LABEL);
        let (b, b2, l) = (button.as_ptr() as usize, button2.as_ptr() as usize, label.as_ptr() as usize);
        assert!(is_ours(base, b, &[b], l));
        assert!(is_ours(base, b2, &[b, b2], l));
        assert!(!is_ours(base, b, &[], l));
        assert!(!is_ours(base, b + 8, &[b], l));
        assert!(!is_ours(base + 8, b, &[b], l));
        label[0x198 / 8] = 1;
        assert!(!is_ours(base, b, &[b], label.as_ptr() as usize), "the memory went to another text");
    }

    #[test]
    fn nothing_is_left_to_the_game_before_a_page_was_read() {
        let _alone = alone();
        assert!(!takes_the_press());
    }
}
