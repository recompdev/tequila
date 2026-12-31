use super::*;
use crate::render::pt::scene::{
    PT_SLOT_KIND_RAW_BUFFER as RAW, PT_SLOT_KIND_TEX2D as TEX, PT_SLOT_KIND_TYPED_UINT as UINT,
};
use std::cell::Cell;

/// A title that writes its slots, and the table as `PtSlots` has it.
struct Title {
    turns: Vec<u32>,
    table: Vec<PtSlotMeta>,
}

impl Title {
    fn new(slots: usize) -> Self {
        Self {
            turns: vec![0; slots],
            table: vec![PtSlotMeta::invalid(); slots],
        }
    }
    fn write(&mut self, slot: usize, kind: u8, len: u32) {
        self.turns[slot] += 1;
        self.table[slot] = match kind {
            0 => PtSlotMeta::invalid(),
            _ => PtSlotMeta::new(kind, true, self.turns[slot] as u16, len % 16, len),
        };
    }
}

#[test]
fn copies_without_the_slots_nobody_wrote_are_the_whole_table() {
    const SLOTS: usize = 3000;
    const LINES: usize = 3200;
    let mut title = Title::new(SLOTS);
    let mut reach = Reach::default();
    assert_eq!(reach.of(SLOTS, |_| false), 0);
    // New memory has anything in it.
    let mut flights: [(Vec<PtSlotMeta>, Rest); 3] =
        std::array::from_fn(|_| (vec![PtSlotMeta::new(7, true, 0xffff, 1, 2); LINES], Rest::default()));
    for round in 0..60usize {
        // The title goes further up now and then, and empties slots, the last one too.
        let last = 400 + round / 7 * 300;
        for n in 0..50 {
            title.write((round * 131 + n * 17) % last, (n % 4) as u8, (round + n) as u32);
        }
        title.write(last, (round % 2) as u8, 9);
        // One flight sits out several frames, as those do that the card is slow with.
        let (memory, rest) = &mut flights[if round % 7 < 5 { round % 2 } else { 2 }];
        let spare = (round % 3 == 0).then(|| {
            let slot = SLOTS + round * 37 % (LINES - SLOTS);
            (slot as u32, PtSlotMeta::new(RAW, true, 0, 4, slot as u32))
        });
        let lines = reach.of(SLOTS, |slot| title.turns[slot] != 0);
        assert_eq!(lines, last + 1);
        unsafe { rest.write(&title.table[..lines], memory.as_mut_ptr(), LINES, spare) };
        let mut whole = title.table.clone();
        whole.resize(LINES, PtSlotMeta::invalid());
        if let Some((slot, line)) = spare {
            whole[slot as usize] = line;
        }
        assert!(*memory == whole, "round {round}");
    }
}

#[test]
fn a_slot_nobody_writes_needs_no_second_look() {
    let mut title = Title::new(64);
    title.write(5, RAW, 2000);
    title.write(6, UINT, 400);
    title.write(7, TEX, 0);
    // A view of nothing yet: as wrong the next time.
    title.write(8, 0, 0);
    let mut asked = Asked::default();
    asked[..5].copy_from_slice(&[(5, RAW), (6, UINT), (0, RAW), (7, TEX), (8, RAW)]);
    asked[9] = (9, 0);
    let mut held = Held::default();
    let says = |title: &Title| -> Few { asked.map(|(slot, _)| title.table[slot as usize]) };
    let learn = |held: &mut Held, title: &Title| {
        let there = |slot: u32, turn| title.turns[slot as usize] == turn;
        assert!(held.answer(&asked, there).is_none());
        let turns = held.turns(&asked, there);
        held.keep(&asked, turns, &says(title), there, |_| true);
        assert_eq!(
            held.answer(&asked, there).map(|few| few[..5].to_vec()),
            Some(says(title)[..5].to_vec())
        );
    };
    learn(&mut held, &title);
    for slot in [5, 6, 7, 8] {
        title.write(slot, RAW, 3000);
        if slot == 7 {
            title.write(slot, TEX, 0);
        }
        learn(&mut held, &title);
    }
    // Buffers the title takes turns with are known side by side.
    title.write(20, RAW, 1);
    title.write(21, RAW, 2);
    let there = |slot: u32, turn| title.turns[slot as usize] == turn;
    for slot in [20, 21] {
        let mut one = Asked::default();
        one[0] = (slot, RAW);
        let turns = held.turns(&one, there);
        held.keep(
            &one,
            turns,
            &one.map(|(slot, _)| title.table[slot as usize]),
            there,
            |_| true,
        );
    }
    assert!(held.answer(&asked, there).is_some());
    let n = held.known.len();
    assert_eq!(n, 6);
}

#[test]
fn what_may_change_unseen_is_not_held() {
    let mut title = Title::new(32);
    title.write(3, TEX, 0);
    let mut asked = Asked::default();
    asked[3] = (3, TEX);
    let few = |title: &Title| {
        let mut few = Few::default();
        few[3] = title.table[3];
        few
    };
    let mut held = Held::default();
    {
        // A texture of the files goes and comes again without a turn.
        let there = |slot: u32, turn| title.turns[slot as usize] == turn;
        let turns = held.turns(&asked, there);
        held.keep(&asked, turns, &few(&title), there, |_| false);
        assert!(held.answer(&asked, there).is_none());
        // One that is on its way may be there at the next look.
        held.keep(&asked, turns, &Few::default(), there, |_| true);
        assert!(held.answer(&asked, there).is_none());
    }
    // Written while all slots were gone through: nobody knows which of the two the look saw.
    asked[3].1 = RAW;
    let turns = held.turns(&asked, |slot, turn| title.turns[slot as usize] == turn);
    let seen = few(&title);
    title.write(3, RAW, 64);
    held.keep(
        &asked,
        turns,
        &seen,
        |slot, turn| title.turns[slot as usize] == turn,
        |_| true,
    );
    assert!(held.known.is_empty());
    // One that is written all the time is found from its last turn on, and given up in the end.
    title.turns[3] = TRIES - 1;
    let tried = Cell::new(0);
    let there = |title: &Title, slot: u32, turn| {
        tried.set(tried.get() + 1);
        title.turns[slot as usize] == turn
    };
    let turns = held.turns(&asked, |s, t| there(&title, s, t));
    assert_eq!((turns[3], tried.get()), (Some(TRIES - 1), TRIES));
    held.keep(&asked, turns, &few(&title), |s, t| there(&title, s, t), |_| true);
    title.turns[3] += 2;
    tried.set(0);
    assert_eq!(held.turns(&asked, |s, t| there(&title, s, t))[3], Some(TRIES + 1));
    assert_eq!(tried.get(), 3);
    title.turns[3] += TRIES;
    assert_eq!(held.turns(&asked, |s, t| there(&title, s, t))[3], None);
}

#[test]
fn what_is_known_stays_small() {
    let mut held = Held::default();
    for slot in 1..=200 {
        let mut asked = Asked::default();
        asked[0] = (slot, RAW);
        let mut few = Few::default();
        few[0] = PtSlotMeta::new(RAW, true, 1, 0, slot);
        let turns = held.turns(&asked, |_, turn| turn == 1);
        held.keep(&asked, turns, &few, |_, turn| turn == 1, |_| true);
        assert_eq!(held.answer(&asked, |_, turn| turn == 1).map(|f| f[0]), Some(few[0]));
        assert!(held.known.len() <= ROOM);
    }
}

#[test]
fn a_look_serves_the_next_pass_only() {
    let at = Instant::now();
    let last = Last {
        table: 0,
        len: 0,
        frame: 7,
        at,
    };
    assert!(last.serves(7, at) && last.serves(7, at + YOUNG / 2));
    assert!(!last.serves(7, at + YOUNG) && !last.serves(8, at));
}

#[test]
fn nothing_is_kept_before_tracing_starts() {
    let looks = Looks::default();
    assert!(looks.last.is_none());
    assert_eq!(looks.held.known.capacity(), 0);
    assert!(!PtSlots::needed());
}
