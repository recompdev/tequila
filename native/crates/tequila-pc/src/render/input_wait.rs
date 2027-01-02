//! Where the card is the limit, a tick begins so late that its frame reaches the card as the card is done with the one before. On any card, without the
//! driver's help. `LARP_PREINPUT_GPU_WAIT=1`; without it, or with 0, nothing here runs.
//!
//! With the card as the limit there is nearly always a whole frame in line before the one it works on. What the player did was read before that wait, and
//! is that much older when it is shown. Reflex takes the wait to where no input was read yet ([`super::reflex`], [`super::tickhold`]), and so does Anti-Lag 2
//! ([`super::antilag`]). Where neither runs and no pictures are generated, this does ([`others`]).
//!
//! Two times are known of each frame: how long after its input its first work was handed to the card (its lead), and how long the card was at it. From the
//! middle one of the last [`WINDOW`] of the second comes when the card will be done with the frame ahead. The next tick begins a lead and some room before
//! that ([`Book::until`]), by the same sleep that waits for the limit of the frame rate ([`super::pace::before_input`]), so there is one sleep and not two.
//!
//! A frame that came too late leaves the card without work for a moment, and seen from its fence that moment looks like work. Left alone the card's time
//! would seem to grow, the next tick would begin later still, and so on. So it is asked at every submission whether the card had run out. A frame for which
//! it had adds [`STEP`] to the room, each of the others gives [`BACK`] of it back.
//!
//! A tick waits for a time and never for the card: [`MOST`] or the usual length of a frame, whichever is less. A card that stands still stops telling when it
//! is done, and then nothing is waited for at all. The one thread that does wait for the card ([`follow`]) is waited for by nobody.
//!
//! Opt-in: what it costs in pictures a second where a frame's lead varies much is known from a model only, not from play.
//!
//! The rule and its numbers are adapted from EngineHook's `present/input_wait.rs` (GPL-3.0-or-later).
use std::collections::VecDeque;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D12::{D3D12_FENCE_FLAG_NONE, ID3D12CommandQueue, ID3D12Device, ID3D12Fence};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST, WaitForSingleObject};

/// So many frames say how long the next one takes.
const WINDOW: usize = 9;
/// Frames that were handed to the card and are not known to be done: more than there can be.
const AWAY: usize = 16;
/// Frames the render thread began and the card's thread did not, at the most.
const DRAWN: usize = 4;
/// What the card is done with may be so many frames behind the tick. Further back it says nothing of it.
const BEHIND: u64 = 4;
/// Between a frame's first work and the card being free.
const ROOM: Duration = Duration::from_millis(2);
/// What a frame that found the card without work adds to it, what each other one takes back, and the most there can be.
const STEP: Duration = Duration::from_millis(1);
const BACK: Duration = Duration::from_micros(20);
const ADDED_MOST: Duration = Duration::from_millis(8);
/// No tick waits for longer, whatever the clocks say.
const MOST: Duration = Duration::from_millis(100);
/// A card that is not done with a frame for so long stands still.
const STILL: Duration = Duration::from_secs(2);

/// The last [`WINDOW`] of a time.
#[derive(Default)]
struct Times(VecDeque<Duration>);

impl Times {
    fn add(&mut self, time: Duration) {
        if self.0.len() == WINDOW {
            self.0.pop_front();
        }
        self.0.push_back(time);
    }

    /// The one that `shorter` others are no longer than. None before there are enough.
    fn after(&self, shorter: usize) -> Option<Duration> {
        if self.0.len() < WINDOW {
            return None;
        }
        let mut all: Vec<_> = self.0.iter().copied().collect();
        all.sort_unstable();
        all.get(shorter).copied()
    }

    fn middle(&self) -> Option<Duration> {
        self.after(WINDOW / 2)
    }

    /// All but the longest: one tick in so many may take long and find the card waiting, which costs less than all of them beginning early for it.
    fn nearly_longest(&self) -> Option<Duration> {
        self.after(WINDOW - 2)
    }
}

/// A frame from its tick on.
#[derive(Clone, Copy)]
struct Frame {
    number: u64,
    input: Instant,
    /// When its first work was handed over, and whether the card was ever found without any.
    first: Option<Instant>,
    dry: bool,
}

/// What is known of the frames on their way, in the order in which the engine's threads have them.
#[derive(Default)]
struct Book {
    /// The last tick that built a frame, or that is about to.
    last: u64,
    ticking: Option<Frame>,
    built: Option<Frame>,
    /// None: a picture no tick made, as on the loading screen.
    drawn: VecDeque<Option<Frame>>,
    fed: Option<Frame>,
    /// With the number the card says when it is done.
    away: VecDeque<(u64, Frame)>,
    leads: Times,
    works: Times,
    done: Option<(u64, Instant)>,
    added: Duration,
}

impl Book {
    /// A tick reads its input.
    fn input(&mut self, now: Instant) {
        self.last += 1;
        self.ticking = Some(Frame { number: self.last, input: now, first: None, dry: false });
    }

    /// It has built its frame. (Outside of a tick, and the second time in one, nothing.)
    fn built(&mut self) {
        if let Some(frame) = self.ticking.take() {
            self.built = Some(frame);
        }
    }

    /// It is over. One that built nothing has no frame on the card to come, and its number is the next one's.
    fn tick_over(&mut self) {
        if self.ticking.take().is_some() {
            self.last -= 1;
        }
    }

    fn drawn(&mut self) {
        if self.drawn.len() == DRAWN {
            self.drawn.pop_front();
        }
        self.drawn.push_back(self.built.take());
    }

    fn opened(&mut self) {
        self.fed = self.drawn.pop_front().flatten();
    }

    /// Work was handed to the card, which had none left (`ran_dry`).
    fn sent(&mut self, ran_dry: bool, now: Instant) {
        if let Some(frame) = &mut self.fed {
            frame.first.get_or_insert(now);
            frame.dry |= ran_dry;
        }
    }

    /// All of a frame was handed over, the last of it as `number`. Whether the card is to be asked when it is done with that.
    fn shown(&mut self, number: u64) -> bool {
        let Some((frame, first)) = self.fed.take().and_then(|f| Some((f, f.first?))) else {
            // The card works on something no tick made, or nobody followed it: what came before says nothing of what comes behind.
            self.forget();
            return false;
        };
        self.leads.add(first.saturating_duration_since(frame.input));
        if self.away.len() == AWAY {
            self.away.pop_front();
        }
        self.away.push_back((number, frame));
        true
    }

    /// The card is done with what was handed over as `number`.
    fn done(&mut self, number: u64, now: Instant) {
        while self.away.pop_front_if(|(n, _)| *n < number).is_some() {}
        let Some((_, frame)) = self.away.pop_front_if(|(n, _)| *n == number) else { return };
        // (Without the one before it is not known when the card began.)
        if let (Some((before, free)), Some(first)) = (self.done, frame.first)
            && before + 1 == frame.number
        {
            self.works.add(now.saturating_duration_since(free.max(first)));
        }
        self.done = Some((frame.number, now));
        self.added = if frame.dry { (self.added + STEP).min(ADDED_MOST) } else { self.added.saturating_sub(BACK) };
    }

    /// The frames so far count no longer. (The room stays: it says something of the machine.)
    fn forget(&mut self) {
        self.away.clear();
        self.done = None;
        (self.leads, self.works) = Default::default();
    }

    /// Until when a tick that could begin `now` waits. None: not at all, for the card is free by then or nothing is known.
    fn until(&self, now: Instant) -> Option<Instant> {
        let (done, at) = self.done?;
        let ahead = self.last.checked_sub(done).filter(|&ahead| ahead <= BEHIND)?;
        let (work, lead) = (self.works.middle()?, self.leads.nearly_longest()?);
        let free = at + work * ahead as u32;
        let begin = free.checked_sub(lead + ROOM + self.added)?;
        (begin > now).then(|| begin.min(now + work.min(MOST)))
    }
}

static BOOK: Mutex<Option<Book>> = Mutex::new(None);
/// Nobody can say any longer when the card is done.
static BLIND: AtomicBool = AtomicBool::new(false);
/// Since the last line: ticks held, microseconds of that, and frames that found the card without work.
static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn asked_for(value: Option<&str>) -> bool {
    value.is_some_and(|v| ["1", "on", "true", "yes"].iter().any(|on| v.trim().eq_ignore_ascii_case(on)))
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = asked_for(std::env::var("LARP_PREINPUT_GPU_WAIT").ok().as_deref());
        if on {
            tracing::info!("input wait: where the card is the limit and nobody else holds the ticks for it, they wait for it before they read their input");
        }
        on
    }) && !BLIND.load(Relaxed)
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

fn with<R>(f: impl FnOnce(&mut Book) -> R) -> Option<R> {
    on().then(|| f(lock(&BOOK).get_or_insert_default()))
}

/// Whether somebody else holds the ticks for the card, or the pictures come at a beat of their own.
fn others() -> bool {
    super::reflex::now() != 0 || super::antilag::requested() == Some(true) || super::generate::asked().0 > 0
}

/// Until when the tick that could begin `now` waits for the card. `limited`: another library already sleeps before it.
pub(super) fn until(limited: bool, now: Instant) -> Option<Instant> {
    if !on() || limited || others() {
        return None;
    }
    let until = with(|book| book.until(now))??;
    COUNTS[0].fetch_add(1, Relaxed);
    COUNTS[1].fetch_add(until.duration_since(now).as_micros() as u64, Relaxed);
    Some(until)
}

/// The tick reads its input next, all waits being over.
pub(super) fn input() {
    with(|book| book.input(Instant::now()));
}

pub(super) fn frame_built() {
    with(Book::built);
}

pub(super) fn tick_over() {
    with(Book::tick_over);
}

/// The render thread begins a frame.
pub(super) fn drawn() {
    with(Book::drawn);
}

/// The thread that feeds the card begins one.
pub(super) fn submit_begin() {
    with(Book::opened);
}

/// Follows the graphics queue.
struct Card {
    fence: ID3D12Fence,
    /// The last number it was given. Held while it gets one, so that they come in their order.
    given: Mutex<u64>,
    ends: SyncSender<u64>,
}

static CARD: OnceLock<Option<Card>> = OnceLock::new();

/// The graphics queue was just given something, at `at`.
pub(super) fn sent(queue: &ID3D12CommandQueue, at: Instant) {
    if !on() {
        return;
    }
    let card = CARD.get_or_init(|| {
        let card = Card::new(queue).inspect_err(|e| tracing::warn!("input wait: the card is not followed, no tick waits for it: {e}")).ok();
        BLIND.fetch_or(card.is_none(), Relaxed);
        card
    });
    let Some(card) = card else { return };
    let mut given = lock(&card.given);
    // (Before the new number goes on the queue: whether the card was through with all that came before this.)
    // SAFETY: a fence that lives as long as the process, and a queue of its device.
    let (ran_dry, signalled) = unsafe { (card.fence.GetCompletedValue() >= *given, queue.Signal(&card.fence, *given + 1).is_ok()) };
    if signalled {
        *given += 1;
        drop(given);
        with(|book| book.sent(ran_dry, at));
    }
}

/// All of a frame was handed to the card, and its present comes next.
pub(super) fn shown() {
    if !on() {
        return;
    }
    let card = CARD.get().and_then(Option::as_ref);
    let number = card.map_or(0, |card| *lock(&card.given));
    let asks = with(|book| {
        COUNTS[2].fetch_add(book.fed.is_some_and(|f| f.dry).into(), Relaxed);
        book.shown(number)
    });
    if let Some(card) = card.filter(|_| asks == Some(true)) {
        // (No room: this one's end stays unknown, and nobody waits for that.)
        let _ = card.ends.try_send(number);
    }
}

/// How a wait for the card ended.
#[derive(Debug, PartialEq)]
enum Ended {
    Done,
    /// The card has not come so far yet.
    Still,
    /// There is no card any more.
    Gone,
}

fn event() -> windows::core::Result<OwnedHandle> {
    // SAFETY: a new event of this process, which the handle owns from here on.
    unsafe { CreateEventW(None, false, false, None).map(|event| OwnedHandle::from_raw_handle(event.0)) }
}

/// Waits until the card has come to `number`, for `most` at the longest.
fn reaches(fence: &ID3D12Fence, event: &OwnedHandle, number: u64, most: Duration) -> Ended {
    let handle = HANDLE(event.as_raw_handle());
    let until = Instant::now() + most;
    // SAFETY: a live fence and a live event.
    if unsafe { fence.SetEventOnCompletion(number, handle) }.is_err() {
        return Ended::Gone;
    }
    loop {
        // (The fence has the last word: the event may still be set for a number that was waited for in vain before.)
        // SAFETY: as above.
        match unsafe { fence.GetCompletedValue() } {
            // (What a fence says whose device was removed.)
            u64::MAX => return Ended::Gone,
            now if now >= number => return Ended::Done,
            _ => {}
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ended::Still;
        }
        // SAFETY: as above.
        unsafe { WaitForSingleObject(handle, left.as_millis() as u32 + 1) };
    }
}

impl Card {
    fn new(queue: &ID3D12CommandQueue) -> windows::core::Result<Card> {
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: plain questions and a creation, on a live queue.
        let fence: ID3D12Fence = unsafe {
            queue.GetDevice(&mut device)?;
            device.ok_or_else(windows::core::Error::empty)?.CreateFence(0, D3D12_FENCE_FLAG_NONE)?
        };
        let (ends, all) = sync_channel(AWAY);
        let (of, event) = (fence.clone(), event()?);
        std::thread::Builder::new().name("pc-input-wait".into()).spawn(move || follow(&of, &event, &all))?;
        Ok(Card { fence, given: Mutex::new(0), ends })
    }
}

/// Writes down when the card is done with each frame.
fn follow(fence: &ID3D12Fence, event: &OwnedHandle, all: &Receiver<u64>) {
    // SAFETY: this thread's own. (How late it is, is taken for the card's.)
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    for number in all {
        loop {
            match reaches(fence, event, number, STILL) {
                Ended::Done => {
                    let now = Instant::now();
                    with(|book| book.done(number, now));
                    break;
                }
                Ended::Still => {
                    with(Book::forget);
                }
                Ended::Gone => {
                    BLIND.store(true, Relaxed);
                    tracing::warn!("input wait: the card no longer says what it is done with; no tick waits for it any more");
                    return;
                }
            }
        }
    }
}

/// The log's line of what was counted since the last. None while it is off.
pub(super) fn line() -> Option<String> {
    let (added, work, lead) = with(|book| (book.added, book.works.middle(), book.leads.nearly_longest()))?;
    let [held, time, dry] = COUNTS.each_ref().map(|c| c.swap(0, Relaxed));
    let ms = |time: Duration| time.as_secs_f64() * 1e3;
    Some(format!(
        "input wait: {held} ticks held for the card, {:.1} ms each; {dry} frames found it without work; it takes {:.1} ms for a frame, whose first work comes {:.1} ms after its input; {:.2} ms of room",
        time as f64 / 1e3 / held.max(1) as f64,
        ms(work.unwrap_or_default()),
        ms(lead.unwrap_or_default()),
        ms(ROOM + added),
    ))
}

#[cfg(test)]
#[path = "input_wait_tests.rs"]
mod tests;
