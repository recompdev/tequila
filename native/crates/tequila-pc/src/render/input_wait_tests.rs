use super::*;

const MS: Duration = Duration::from_millis(1);

fn times(of: impl IntoIterator<Item = u32>) -> Times {
    let mut times = Times::default();
    of.into_iter().for_each(|ms| times.add(ms * MS));
    times
}

/// One whose card takes 16 ms, done with frame 10 at `at`, and whose frames' first work comes 6 ms after their input.
fn known(at: Instant, last: u64) -> Book {
    Book { last, leads: times([6; WINDOW]), works: times([16; WINDOW]), done: Some((10, at)), ..Book::default() }
}

#[test]
fn it_is_off_unless_asked_for() {
    assert!([None, Some(""), Some("0"), Some("off"), Some("what")].iter().all(|v| !asked_for(*v)));
    assert!(["1", " on ", "TRUE"].iter().all(|v| asked_for(Some(v))));
}

#[test]
fn nine_frames_say_it_and_the_oldest_goes() {
    let mut it = times(1..=8);
    assert_eq!((it.middle(), it.nearly_longest()), (None, None));
    it.add(9 * MS);
    assert_eq!((it.middle(), it.nearly_longest()), (Some(5 * MS), Some(8 * MS)));
    // The first of them goes, and one long frame is neither the usual one nor what all others begin early for.
    it.add(500 * MS);
    assert_eq!((it.middle(), it.nearly_longest()), (Some(6 * MS), Some(9 * MS)));
    (0..WINDOW).for_each(|_| it.add(3 * MS));
    assert_eq!((it.middle(), it.nearly_longest()), (Some(3 * MS), Some(3 * MS)));
}

#[test]
fn a_tick_begins_a_lead_and_some_room_before_the_card_is_free() {
    let at = Instant::now();
    // The card is done with 11 in 16 ms, or with 12 in 32: 8 ms before that.
    assert_eq!(known(at, 11).until(at), Some(at + 8 * MS));
    assert_eq!(known(at, 12).until(at + 10 * MS), Some(at + 24 * MS));
    assert_eq!(known(at, 11).until(at + 8 * MS), None, "it is due");
    // The card has nothing ahead: the processor is the limit.
    assert_eq!(known(at, 10).until(at), None);
    let book = Book { added: 3 * MS, ..known(at, 11) };
    assert_eq!(book.until(at), Some(at + 5 * MS));
    assert_eq!(Book::default().until(at), None);
    assert_eq!(Book { works: times([16; WINDOW - 1]), ..known(at, 11) }.until(at), None, "too few");
}

#[test]
fn a_card_that_stands_still_holds_no_tick_for_long() {
    let at = Instant::now();
    // It was done with 10 and with nothing since. No tick waits for longer than a frame takes, and soon none waits at all.
    for last in 10..40 {
        for later in 0..200 {
            let now = at + later * MS;
            if let Some(until) = known(at, last).until(now) {
                assert!(until > now && until - now <= 16 * MS, "{last} {later}");
                assert!(last <= 10 + BEHIND && later < 16 * BEHIND as u32, "{last} {later}");
            }
        }
    }
    // Frames of seconds, as behind a stall.
    let book = Book { works: times([3000; WINDOW]), ..known(at, 12) };
    assert_eq!(book.until(at), Some(at + MOST));
    // What the follower does when it gives up on a frame.
    let mut book = known(at, 11);
    book.forget();
    assert_eq!(book.until(at), None);
}

/// One frame, all of it in a moment.
fn frame(book: &mut Book, number: u64, ran_dry: bool, now: Instant) {
    book.input(now);
    book.built();
    book.tick_over();
    book.drawn();
    book.opened();
    book.sent(ran_dry, now);
    book.sent(false, now);
    assert!(book.shown(number));
    book.done(number, now + 10 * MS);
}

#[test]
fn a_card_without_work_makes_room_and_the_room_goes_again() {
    let (mut book, now) = (Book::default(), Instant::now());
    frame(&mut book, 1, true, now);
    assert_eq!(book.added, STEP);
    frame(&mut book, 2, false, now);
    assert_eq!(book.added, STEP - BACK);
    (3..53).for_each(|n| frame(&mut book, n, false, now));
    assert_eq!(book.added, Duration::ZERO);
    (53..80).for_each(|n| frame(&mut book, n, true, now));
    assert_eq!(book.added, ADDED_MOST);
}

#[test]
fn frames_keep_their_numbers_from_their_input_to_the_card() {
    let at = Instant::now();
    let mut book = Book::default();
    for n in 1..=12u32 {
        let input = at + n * 20 * MS;
        book.input(input);
        book.built();
        // (The heaps may turn once more.)
        book.built();
        book.tick_over();
        book.drawn();
        book.opened();
        book.sent(false, input + 7 * MS);
        book.sent(false, input + 9 * MS);
        assert!(book.shown(n.into()));
        book.done(n.into(), input + 19 * MS);
    }
    // The card was free before each of them: it began with their first work.
    assert_eq!((book.leads.middle(), book.works.middle()), (Some(7 * MS), Some(12 * MS)));
    assert_eq!((book.last, book.done.unwrap().0), (12, 12));
    // A tick that builds nothing leaves its number to the next.
    book.input(at);
    book.tick_over();
    assert_eq!(book.last, 12);
    // Done with something nobody knows: nothing.
    book.done(99, at);
    assert_eq!(book.done.unwrap().0, 12);
}

#[test]
fn an_end_nobody_told_of_leaves_out_one_time_only() {
    let (mut book, now) = (Book::default(), Instant::now());
    frame(&mut book, 1, false, now);
    frame(&mut book, 2, false, now);
    assert_eq!(book.works.0.len(), 1);
    // The third one's end is not told, the fourth one's is.
    for n in [3, 4] {
        book.input(now);
        book.built();
        book.drawn();
        book.opened();
        book.sent(false, now);
        assert!(book.shown(n));
    }
    book.done(4, now + 10 * MS);
    assert!(book.away.is_empty());
    assert_eq!((book.works.0.len(), book.done.unwrap().0), (1, 4));
    frame(&mut book, 5, false, now);
    assert_eq!(book.works.0.len(), 2);
}

#[test]
fn a_picture_no_tick_made_begins_it_anew() {
    let at = Instant::now();
    let mut book = known(at, 11);
    book.drawn();
    book.opened();
    book.sent(true, at);
    assert!(!book.shown(5));
    assert!(book.until(at).is_none() && book.works.0.is_empty() && book.added.is_zero());
    // Nor are there ever more of them than there can be.
    (0..50).for_each(|_| book.drawn());
    assert_eq!(book.drawn.len(), DRAWN);
}

/// An engine of three threads and a card. Everything is told at its time and nothing before.
struct Model {
    book: Book,
    start: Instant,
    /// When the tick, the render thread and the card are free, in microseconds.
    free: [u64; 3],
    /// What is still to be told: when, in which order, and what.
    later: Vec<(u64, u64, Told)>,
    order: u64,
    number: u64,
}

#[derive(Clone, Copy)]
enum Told {
    Built,
    Drawn,
    Sent(bool),
    Shown(u64),
    Done(u64),
}

impl Model {
    fn new() -> Model {
        Model { book: Book::default(), start: Instant::now(), free: [0; 3], later: Vec::new(), order: 0, number: 0 }
    }

    fn at(&self, us: u64) -> Instant {
        self.start + Duration::from_micros(us)
    }

    fn says(&mut self, at: u64, told: Told) {
        self.order += 1;
        self.later.push((at, self.order, told));
    }

    fn tell(&mut self, now: u64) {
        self.later.sort_by_key(|&(at, order, _)| (at, order));
        let due = self.later.partition_point(|&(at, ..)| at <= now);
        for (at, _, told) in self.later.drain(..due).collect::<Vec<_>>() {
            let at = self.at(at);
            match told {
                Told::Built => self.book.built(),
                Told::Drawn => {
                    self.book.drawn();
                    self.book.opened();
                }
                Told::Sent(dry) => self.book.sent(dry, at),
                Told::Shown(n) => assert!(self.book.shown(n)),
                Told::Done(n) => self.book.done(n, at),
            }
        }
    }

    /// A frame with these times of the tick, the drawing and the card. From its input to the card being done with it, and when that was.
    fn frame(&mut self, [tick, draw, card]: [u64; 3], holds: bool) -> (u64, u64) {
        let ready = self.free[0];
        self.tell(ready);
        let until = self.book.until(self.at(ready)).filter(|_| holds);
        let input = until.map_or(ready, |until| until.duration_since(self.start).as_micros() as u64);
        self.tell(input);
        self.book.input(self.at(input));
        self.number += 1;
        let built = input + tick;
        self.says(built, Told::Built);
        let began = built.max(self.free[1]);
        self.says(began, Told::Drawn);
        let before = self.free[2];
        let first = began + draw / 4;
        self.says(first, Told::Sent(before <= first));
        let sent = began + draw;
        self.says(sent, Told::Shown(self.number));
        let done = (before.max(first) + card).max(sent);
        self.says(done, Told::Done(self.number));
        // The present returns once the card is done with the frame before.
        self.free = [began, sent.max(before), done];
        (done - input, done)
    }

    /// The usual time from the input to the card being done, and that of a frame, behind the first hundred.
    fn run(works: impl Fn(u64) -> [u64; 3], holds: bool) -> (u64, u64) {
        let mut model = Model::new();
        let all: Vec<_> = (0..1100).map(|n| model.frame(works(n), holds)).collect();
        let old: u64 = all[100..].iter().map(|f| f.0).sum();
        (old / 1000, (all[1099].1 - all[99].1) / 1000)
    }
}

#[test]
fn with_the_card_as_the_limit_input_is_younger_and_frames_are_as_long() {
    let works = |n: u64| [4_000 + n * 7919 % 900, 5_000 + n * 104_729 % 900, 16_000 + n * 31 % 700];
    let ((old, every), (held_old, held_every)) = (Model::run(works, false), Model::run(works, true));
    println!("{old} -> {held_old} us old, a frame every {every} -> {held_every} us");
    assert!(held_old + 8_000 < old, "{held_old} {old}");
    assert!(held_every <= every + every / 100, "{held_every} {every}");
}

#[test]
fn with_the_processor_as_the_limit_frames_are_as_long() {
    let works = |n: u64| [14_000 + n * 7919 % 900, 9_000, 6_000];
    assert_eq!(Model::run(works, false), Model::run(works, true));
}

/// Ticks that jump between short and long are the hard case: the room has to grow until the card is kept busy, and frames must not grow with it.
#[test]
fn ticks_that_take_turns_cost_no_more_than_a_little() {
    let works = |n: u64| [if n.is_multiple_of(3) { 9_000 } else { 3_000 }, 5_000, 16_000];
    let ((old, every), (held_old, held_every)) = (Model::run(works, false), Model::run(works, true));
    println!("{old} -> {held_old} us old, a frame every {every} -> {held_every} us");
    assert!(held_every <= every + every * 3 / 100, "{held_every} {every}");
}

#[test]
fn a_wait_for_the_card_ends_without_it() {
    let Some(device) = crate::d3d::tests::device() else { return };
    // SAFETY: a plain creation.
    let fence: ID3D12Fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.unwrap();
    let event = event().unwrap();
    let began = Instant::now();
    assert_eq!(reaches(&fence, &event, 1, 30 * MS), Ended::Still);
    assert!(began.elapsed() >= 30 * MS && began.elapsed() < STILL);
    // SAFETY: a live fence.
    unsafe { fence.Signal(1) }.unwrap();
    // (The event is set for the first, which does not make the second one done.)
    assert_eq!(reaches(&fence, &event, 2, 30 * MS), Ended::Still);
    assert_eq!(reaches(&fence, &event, 1, STILL), Ended::Done);
    // SAFETY: as above.
    unsafe { fence.Signal(u64::MAX) }.unwrap();
    assert_eq!(reaches(&fence, &event, 3, STILL), Ended::Gone);
}
