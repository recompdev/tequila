//! The question before the game ends, which the pause menu's "Exit Game" row asks ([`crate::achievements::pause`]). While it is up the pads, keys
//! and mouse are ours, as with the other panels.
//!
//! Enter or A confirms, Esc or B goes back, and either prompt can be clicked. The press that opened the question does not confirm it.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows_sys::Win32::Foundation::{FILETIME, POINT, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTimeEx};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

use super::page::*;
use super::tequila::Click;
use super::{Pane, f1, lock, paint};

/// The key or button that opened it may be heard of only now, and takes nothing.
const LATE: Duration = Duration::from_millis(200);

/// Layout of the VicePatch banner in 1080p units.
const HIGH: f32 = 323.0;
const GROUND: Colour = [31, 31, 45];
const BORDER: Colour = [78, 70, 96];
const PINK: Colour = [240, 110, 160];
const INK: Colour = [236, 236, 242];
const WHITE: Colour = [255; 3];
const PROMPT_Y: f32 = 274.0;
const PROMPT_HEIGHT: f32 = 52.0;
const LABEL_WIDTH: f32 = 52.0;
const KEY_GAP: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Go {
    Confirm,
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Stays,
    Closes,
    Ends,
}

#[derive(Clone, Copy, Debug)]
struct Question {
    opened: Instant,
    autosave: Option<SystemTime>,
    pointer: Option<[i32; 2]>,
}

impl Question {
    fn new(now: Instant, autosave: Option<SystemTime>) -> Self {
        Self { opened: now, autosave, pointer: None }
    }

    fn go(&self, what: Go, now: Instant) -> Outcome {
        match what {
            Go::Back => Outcome::Closes,
            Go::Confirm if now.saturating_duration_since(self.opened) < LATE => Outcome::Stays,
            Go::Confirm => Outcome::Ends,
        }
    }
}

static OPEN: AtomicBool = AtomicBool::new(false);
static QUESTION: Mutex<Option<Question>> = Mutex::new(None);

pub(crate) fn is_open() -> bool {
    OPEN.load(Relaxed)
}

/// Asks. Without the panels' thread nobody could answer, and nothing happens: the game never ends unasked.
pub(crate) fn open() {
    if !super::there_are_any() {
        return tracing::warn!("exit game: the question cannot be shown");
    }
    let autosave = crate::system::last_autosave();
    let mut question = Question::new(Instant::now(), autosave);
    question.pointer = pointer_position();
    *lock(&QUESTION) = Some(question);
    OPEN.store(true, Relaxed);
    tracing::info!("exit game: asking");
    super::page_changed();
}

fn pointer_position() -> Option<[i32; 2]> {
    let mut point = POINT::default();
    // SAFETY: Windows writes to a local point.
    (unsafe { GetCursorPos(&mut point) } != 0).then_some([point.x, point.y])
}

pub(super) fn pointer_moved() {
    if let Some(at) = pointer_position()
        && let Some(question) = lock(&QUESTION).as_mut()
        && question.pointer.replace(at).is_some_and(|before| before != at)
    {
        tequila_input::note_keyboard_mouse();
    }
}

/// Does what the player wants; `end` ends the game.
fn answer(what: Go, now: Instant, end: impl FnOnce(&str)) {
    let mut question = lock(&QUESTION);
    let Some(asked) = question.as_mut() else { return };
    match asked.go(what, now) {
        Outcome::Stays => {}
        Outcome::Closes => {
            *question = None;
            OPEN.store(false, Relaxed);
            tracing::info!("exit game: the player stays");
        }
        // (It stays open, so that nothing reaches the game on its way out.)
        Outcome::Ends => {
            *question = None;
            end("the player chose Exit Game in the pause menu");
        }
    }
}

fn of_key(vk: u8) -> Option<Go> {
    match vk {
        0x0d => Some(Go::Confirm),
        0x1b | 0x08 => Some(Go::Back),
        _ => None,
    }
}

/// What a pad asks with `new`ly pressed wishes. Back goes before all else.
fn of_pad(new: u32) -> Option<Go> {
    [(f1::BACK, Go::Back), (f1::CONFIRM, Go::Confirm)]
        .into_iter()
        .find(|&(wishes, _)| new & wishes != 0)
        .map(|(_, go)| go)
}

fn scale([width, height]: [u32; 2]) -> f32 {
    (height as f32 / 1080.0).min(width as f32 / 1080.0)
}

fn position(picture: [u32; 2], size: [u32; 2]) -> [u32; 2] {
    [picture[0].saturating_sub(size[0]) / 2, picture[1].saturating_sub(size[1])]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Device {
    #[default]
    Keyboard,
    Xbox,
    PlayStation,
}

impl Device {
    fn current() -> Self {
        match tequila_input::last_pad_used() {
            None => Self::Keyboard,
            Some(false) => Self::Xbox,
            Some(true) => Self::PlayStation,
        }
    }

    fn widths(self) -> [f32; 2] {
        match self {
            Self::Keyboard => [68.0, 50.0],
            Self::Xbox | Self::PlayStation => [29.0; 2],
        }
    }
}

struct Prompt {
    right: f32,
    key_width: f32,
}

impl Prompt {
    fn left(&self) -> f32 {
        self.right - self.key_width - KEY_GAP - LABEL_WIDTH
    }
}

/// Yes, then No, in the same positions for painting and pointer input.
fn prompts(wide: f32, device: Device) -> [Prompt; 2] {
    let [yes_width, no_width] = device.widths();
    let no = Prompt { right: wide * (1871.0 / 1920.0), key_width: no_width };
    let yes = Prompt { right: no.left() - 12.0, key_width: yes_width };
    [yes, no]
}

fn button_at(place: [f32; 2], picture: [u32; 2], pane: &Pane, device: Device) -> Option<Go> {
    let em = scale(picture);
    let [x, y] = [0, 1].map(|i| (place[i] * picture[i] as f32 - pane.at[i] as f32) / em);
    if !(PROMPT_Y - PROMPT_HEIGHT / 2.0..PROMPT_Y + PROMPT_HEIGHT / 2.0).contains(&y) {
        return None;
    }
    prompts(pane.size[0] as f32 / em, device).into_iter().zip([Go::Confirm, Go::Back])
        .find_map(|(prompt, go)| (prompt.left()..prompt.right + 6.0).contains(&x).then_some(go))
}

fn local_clock(at: SystemTime) -> Option<String> {
    const UNIX_START: u64 = 116_444_736_000_000_000;
    let since = at.duration_since(UNIX_EPOCH).ok()?;
    let ticks = UNIX_START.checked_add(u64::try_from(since.as_nanos() / 100).ok()?)?;
    let file_time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: the inputs and outputs are local structures; null selects the system time zone.
    unsafe {
        if FileTimeToSystemTime(&file_time, &mut utc) == 0
            || SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &utc, &mut local) == 0
        {
            return None;
        }
    }
    Some(format!("{:02}:{:02}", local.wHour, local.wMinute))
}

pub(crate) fn autosave_text(saved: Option<(SystemTime, u64)>) -> String {
    autosave_in(crate::achievements::text, saved)
}

fn autosave_in(text: fn(&str) -> String, saved: Option<(SystemTime, u64)>) -> String {
    let Some((clock, minutes)) = saved.and_then(|(at, minutes)| Some((local_clock(at)?, minutes))) else {
        return text("exit_game.autosave_unavailable");
    };
    let age = match minutes {
        0 => text("exit_game.autosave_now"),
        1..60 => text("exit_game.autosave_minutes").replace("{0}", &minutes.to_string()),
        60..1440 => text("exit_game.autosave_hours").replace("{0}", &(minutes / 60).to_string()),
        _ => text("exit_game.autosave_days").replace("{0}", &(minutes / 1440).to_string()),
    };
    text("exit_game.autosave").replace("{0}", &clock).replace("{1}", &age)
}

fn page(wide: f32, device: Device, [title, warning, autosave, yes, no]: [String; 5]) -> Page {
    let mut p = Page::wide(wide);
    p.more(HIGH);
    p.fill([0.0, 0.0], [wide, HIGH], GROUND);
    p.fill([0.0, 0.0], [wide, 1.0], BORDER);
    let margin = wide * (69.0 / 1920.0);
    let heading = How::of(WHITE).condensed().bold();
    p.words([margin, 54.0], [wide - 2.0 * margin, 80.0], title.to_uppercase(), heading.em(52.0));

    const STEPS: usize = 96;
    let step = wide * (654.0 / 1920.0) / STEPS as f32;
    for i in 0..STEPS {
        let t = i as f32 / (STEPS - 1) as f32;
        let colour = std::array::from_fn(|c| (f32::from(PINK[c]) * (1.0 - t) + f32::from(GROUND[c]) * t).round() as u8);
        p.fill([margin + step * i as f32, 144.0], [step, 2.0], colour);
    }

    let text_width = wide - 2.0 * margin;
    let body = How::of(INK).em(27.0);
    p.words([margin, 170.0], [text_width, 36.0], warning, body);
    p.words([margin, 206.0], [text_width, 36.0], autosave, body);
    for (prompt, (label, go)) in prompts(wide, device).into_iter().zip([(yes, Go::Confirm), (no, Go::Back)]) {
        let at = [prompt.right - prompt.key_width, PROMPT_Y - 15.0];
        let size = [prompt.key_width, 30.0];
        let centre = [prompt.right - prompt.key_width / 2.0, PROMPT_Y];
        let confirm = go == Go::Confirm;
        if device != Device::Keyboard {
            p.marks.push(Mark::Disc { centre, radius: size[0] / 2.0, colour: WHITE });
        }
        match device {
            Device::Keyboard => {
                p.marks.push(Mark::Outline { at, size, radius: 6.0, colour: WHITE });
                p.words(at, size, if confirm { "Enter" } else { "Esc" }, How::of(WHITE).em(17.0).bold().at(Side::Middle));
            }
            Device::Xbox => p.words(at, size, if confirm { "A" } else { "B" }, How::of(GROUND).em(19.0).bold().at(Side::Middle)),
            Device::PlayStation if confirm => p.marks.push(Mark::Cross { centre, reach: 6.5, weight: 3.0, colour: GROUND }),
            Device::PlayStation => {
                p.marks.push(Mark::Disc { centre, radius: 9.0, colour: GROUND });
                p.marks.push(Mark::Disc { centre, radius: 6.0, colour: WHITE });
            }
        }
        p.words([prompt.left(), PROMPT_Y - 20.0], [LABEL_WIDTH, 40.0], label.to_uppercase(), heading.em(27.0).at(Side::Right));
    }
    p
}

/// What the panels' thread has of it.
#[derive(Default)]
pub(super) struct Shown {
    /// What was painted last: the input prompts, the picture and the age of the last autosave.
    painted: Option<(Device, [u32; 2], Option<(SystemTime, u64)>)>,
    pane: Option<Arc<Pane>>,
    /// What the pad held, while it is open.
    held: Option<u32>,
    /// A click that is answered once the mouse's button is up: the game would take one still held as its own.
    clicked: Option<Go>,
}

impl Shown {
    pub(super) fn pane(&self) -> Option<&Arc<Pane>> {
        self.pane.as_ref()
    }

    /// The keys, pads and mouse while it is open. `key`: one that has just gone down; `held`: what the pad holds.
    pub(super) fn ask(&mut self, key: Option<u8>, held: u32, click: Option<Click>, picture: [u32; 2]) {
        // (What was held while it opened was meant for the menu below.)
        let before = self.held.replace(held).unwrap_or(held);
        let now = Instant::now();
        let end = crate::system::end;
        if let Some(what) = key.and_then(of_key).or_else(|| of_pad(held & !before))
            && (what == Go::Back || self.pane.is_some())
        {
            answer(what, now, end);
        }
        if let Some(click) = click {
            self.clicked = if click.right {
                Some(Go::Back)
            } else {
                self.painted.filter(|(_, seen, _)| *seen == picture).and_then(|(device, _, _)| {
                    self.pane.as_ref().and_then(|pane| button_at(click.at, picture, pane, device))
                })
            };
            // Hit-test before repainting with the wider keyboard keycaps.
            tequila_input::note_keyboard_mouse();
        }
        // SAFETY: plain questions.
        let down = [VK_LBUTTON, VK_RBUTTON].into_iter().any(|button| unsafe { GetAsyncKeyState(i32::from(button)) } < 0);
        if !down && let Some(go) = self.clicked.take() {
            answer(go, now, end);
        }
    }

    /// Paints it anew if it has changed, or takes it away. Whether it did either.
    pub(super) fn repaint(&mut self, picture: [u32; 2], another: bool) -> bool {
        let now = lock(&QUESTION).map(|question| {
            let autosave = question.autosave.map(|at| (at, at.elapsed().unwrap_or_default().as_secs() / 60));
            (Device::current(), picture, autosave)
        });
        if !is_open() {
            (self.held, self.clicked) = (None, None);
        }
        if now == self.painted && !(another && now.is_some()) {
            return false;
        }
        self.painted = now;
        // (The game has ended or the player stays: either way it goes. Without a picture nobody would see it: it waits.)
        let visible = !picture.contains(&0);
        self.pane = now.filter(|_| visible).and_then(|(device, _, autosave)| {
            let text = crate::achievements::text;
            let words = [text("exit_game.question"), text("exit_game.warning"), autosave_text(autosave), text("look.reset.yes"), text("look.reset.no")];
            let em = scale(picture);
            let width = picture[0].min(8192);
            match paint::banner(&page(width as f32 / em, device, words), em, width) {
                Ok((size, texels)) => Some(Arc::new(Pane { at: position(picture, size), size, texels })),
                Err(why) => {
                    tracing::warn!("exit game: {why}");
                    None
                }
            }
        });
        // (A question that cannot be seen is not answered blind.)
        if visible && now.is_some() && self.pane.is_none() {
            answer(Go::Back, Instant::now(), |_| {});
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`QUESTION`] is one for all.
    static ALONE: Mutex<()> = Mutex::new(());

    fn asked() -> Instant {
        let now = Instant::now();
        *lock(&QUESTION) = Some(Question::new(now, None));
        OPEN.store(true, Relaxed);
        now + LATE
    }

    #[test]
    fn only_a_fresh_confirmation_ends_the_game() {
        let _alone = lock(&ALONE);
        let later = asked();
        answer(Go::Confirm, later - LATE, |_| panic!("ended on the press that opened the dialog"));
        assert!(is_open());
        let mut said = Vec::new();
        answer(Go::Confirm, later, |why| said.push(why.to_owned()));
        assert_eq!(said, ["the player chose Exit Game in the pause menu"]);
        assert!(is_open(), "the game gets nothing on its way out");
        answer(Go::Confirm, later, |_| panic!("ended twice"));
        OPEN.store(false, Relaxed);
    }

    #[test]
    fn back_stays_in_the_game() {
        let _alone = lock(&ALONE);
        let later = asked();
        answer(Go::Back, later, |_| panic!("back ended the game"));
        assert!(!is_open());
        answer(Go::Confirm, later, |_| panic!("answered after it closed"));
    }

    #[test]
    fn the_press_that_opened_it_confirms_nothing() {
        let now = Instant::now();
        let question = Question::new(now, None);
        assert_eq!(question.go(Go::Confirm, now), Outcome::Stays);
        assert_eq!(question.go(Go::Confirm, now + LATE), Outcome::Ends);
    }

    #[test]
    fn keys_and_pads_answer() {
        assert_eq!([0x1b, 0x08, 0x0d, 0x25, 0x27, 0x41].map(of_key), [Some(Go::Back), Some(Go::Back), Some(Go::Confirm), None, None, None]);
        assert_eq!(of_pad(f1::CONFIRM | f1::BACK), Some(Go::Back));
        assert_eq!([0, f1::LEFT, f1::RIGHT, f1::CONFIRM].map(of_pad), [None, None, None, Some(Go::Confirm)]);
    }

    #[test]
    fn a_click_finds_its_button_and_nothing_else() {
        let picture = [2560, 1440];
        let em = scale(picture);
        let size = [picture[0], (HIGH * em).ceil() as u32];
        let pane = Pane { at: position(picture, size), size, texels: Vec::new() };
        let wide = size[0] as f32 / em;
        let place = |x: f32, y: f32| [x * em / 2560.0, (pane.at[1] as f32 + y * em) / 1440.0];
        for device in [Device::Keyboard, Device::Xbox, Device::PlayStation] {
            let [yes, no] = prompts(wide, device);
            assert_eq!(button_at(place(yes.right - 1.0, PROMPT_Y), picture, &pane, device), Some(Go::Confirm));
            assert_eq!(button_at(place(no.right - 1.0, PROMPT_Y), picture, &pane, device), Some(Go::Back));
            for miss in [place(wide / 2.0, PROMPT_Y), place(no.right, 1.0), [0.0, 0.0], [1.0, 1.0]] {
                assert_eq!(button_at(miss, picture, &pane, device), None);
            }
        }
    }

    #[test]
    fn autosave_line_shows_local_time_and_elapsed_minutes() {
        let at = UNIX_EPOCH + Duration::from_secs(86_400 * 20_000 + 12 * 3600 + 32 * 60);
        let clock = local_clock(at).expect("system local time");
        // (Not in the language of this PC.)
        let said = |saved| autosave_in(crate::achievements::english, saved);
        assert_eq!(said(Some((at, 12))), format!("Last autosave: {clock} (12 min ago)"));
        assert_eq!(said(None), "Last autosave: unavailable");
    }

    #[test]
    fn the_panel_covers_the_bottom_with_both_prompts_and_the_autosave() {
        let words = [
            "Exit game?",
            "Any progress you haven't saved will be lost.",
            "Last autosave: 02:32 (12 min ago)",
            "Yes",
            "No",
        ].map(String::from);
        let p = page(1920.0, Device::Keyboard, words);
        assert_eq!(p.text(), ["EXIT GAME?", "Any progress you haven't saved will be lost.", "Last autosave: 02:32 (12 min ago)", "Enter", "YES", "Esc", "NO"]);
        let (size, texels) = paint::banner(&p, 1.0, 1920).unwrap();
        assert_eq!((size, position([1920, 1080], size)), ([1920, 323], [0, 757]));
        assert_eq!(texels[0], 0xff4e_4660);
        assert_eq!(texels[1920], 0xff1f_1f2d);
    }

    #[test]
    fn controller_badges_have_a_white_disc_with_the_right_glyph() {
        let render = |device| {
            let words = ["Exit game?", "Warning", "Autosave", "Yes", "No"].map(String::from);
            let p = page(1920.0, device, words);
            let (_, texels) = paint::banner(&p, 1.0, 1920).unwrap();
            (p, texels)
        };
        let (xbox, texels) = render(Device::Xbox);
        assert_eq!(xbox.text(), ["EXIT GAME?", "Warning", "Autosave", "A", "YES", "B", "NO"]);
        let px = |x: usize, y: usize| 1920 * y + x;
        let ground = 0xff1f_1f2d;
        let white = 0xffff_ffff;
        assert_eq!(texels[px(1848, 267)], white);
        assert_eq!(texels[px(1842, 260)], ground);
        let (ps, texels) = render(Device::PlayStation);
        assert_eq!(ps.text(), ["EXIT GAME?", "Warning", "Autosave", "YES", "NO"]);
        assert_eq!(texels[px(1864, 273)], ground); // Circle stroke.
        assert_eq!(texels[px(1856, 273)], white); // Circle centre.
        assert_eq!(texels[px(1753, 273)], ground); // Cross centre.
        assert_eq!(texels[px(1753, 266)], white); // Between the upper ends of the cross.
    }
}
