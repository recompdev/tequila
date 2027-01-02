// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! Programs that run as they stand in waves of half the lanes, and those that
//! look like one and do not.

use super::*;

fn card() -> Options {
    Options { savings: Savings::NONE.with("apart", true).unwrap(), ..CARD }
}

/// What `p` leaves, its lanes in step and, of one group, half a wave behind the
/// other.
fn left(p: &Clean, waves: Option<usize>) -> Memory {
    let words = 64 * 256;
    let fill = |k: u32| (0..words).map(|n: u32| n.wrapping_mul(0x9E37_79B1 + k) >> 7).collect();
    let mut m = Memory { buffers: (0..p.resources.len() as u32).map(fill).collect(), ..Memory::default() };
    match waves {
        None => drop(compute(p, [1; 3], &mut m).unwrap()),
        Some(wave) => run_by_waves(p, wave, &mut m).unwrap(),
    }
    m
}

/// The program runs as it stands in waves of 32, one behind the other.
fn as_it_stands(p: &Clean) {
    let after = halves_on(p, &card());
    assert_eq!((threads_of(&after), &after.bodies), (threads_of(p), &p.bodies), "{}", text::print(&after));
    assert!(left(p, None) == left(&after, Some(32)), "{}", text::print(&after));
    assert_ne!(threads_of(&halves(p)), threads_of(p), "nothing shows it without the plan");
}

fn in_pairs(p: &Clean) {
    assert_eq!(halves_on(p, &card()), halves(p));
    assert_ne!(threads_of(&halves(p)), threads_of(p));
}

impl Test {
    /// One word of several: a program that stores more has lines in an order.
    fn keep_all(&mut self, all: &[Value]) {
        let mut sum = self.n;
        for &v in all {
            let v = if self.b.p.ty(v) == Ty::BOOL {
                let [one, zero] = [1, 0].map(|k| self.b.u32(k));
                self.b.make(Op::Select, Ty::U32, &[v, one, zero])
            } else if self.b.p.ty(v) == Ty::F32 {
                self.b.make(Op::Bits, Ty::U32, &[v])
            } else {
                v
            };
            sum = self.word(Op::IntMul, sum, 31);
            sum = self.b.make(Op::IntAdd, Ty::U32, &[sum, v]);
        }
        self.keep(sum);
    }

    /// A word by the group's number, of a view nobody writes or of `seen`.
    fn of_group(&mut self, written: bool) -> Value {
        let table = if written { self.seen } else { self.b.resource(Class::Read, Shape::Bytes, entry(2)) };
        let id = self.b.input(Input::GroupId(0), Ty::U32);
        let at = self.word(Op::IntMul, id, 4);
        self.b.load(whole(table), bytes(at, 20), Ty::U32)
    }
}

/// Of a value the whole group has, each half knows what the wave would answer.
#[test]
fn a_question_the_group_agrees_on_is_each_halfs() {
    for threads in [[64, 1, 1], [8, 8, 1], [6, 8, 1], [4, 4, 8]] {
        let mut t = Test::new(threads);
        let k = t.of_group(false);
        let (odd, float) = (t.has(k, 1), t.b.make(Op::UnsignedToFloat, Ty::F32, &[k]));
        let all = [
            t.b.make(Op::AnyLane, Ty::BOOL, &[odd]),
            t.b.make(Op::FirstLane, Ty::U32, &[k]),
            t.b.make(Op::Reduce(Scan::UnsignedMin), Ty::U32, &[k]),
            t.b.make(Op::Reduce(Scan::SignedMax), Ty::U32, &[k]),
            t.b.make(Op::Reduce(Scan::Or), Ty::U32, &[k]),
            t.b.make(Op::Reduce(Scan::FloatMax), Ty::F32, &[float]),
        ];
        t.keep_all(&all);
        as_it_stands(&t.finish());
    }
}

/// A count and a sum grow with the lanes, a lane by its number may be of the
/// other half, and what each thread has is no answer for all.
#[test]
fn a_question_about_the_lanes_is_the_waves() {
    for which in 0..7 {
        let mut t = Test::new([8, 8, 1]);
        let k = t.of_group(false);
        let odd = t.has(k, 1);
        let forty = t.b.u32(40);
        let v = match which {
            0 => t.b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[k]),
            1 => t.b.make(Op::Reduce(Scan::Xor), Ty::U32, &[k]),
            2 => t.b.make(Op::CountLanes, Ty::U32, &[odd]),
            3 => t.b.make(Op::LaneAt, Ty::U32, &[k, forty]),
            4 => t.b.make(Op::FirstLane, Ty::U32, &[t.n]),
            5 => t.b.make(Op::IsFirstLane, Ty::BOOL, &[]),
            _ => t.b.make(Op::LaneIndex, Ty::U32, &[]),
        };
        t.keep_all(&[v]);
        in_pairs(&t.finish());
    }
}

/// One half may come by after the other stored there, through another view too.
#[test]
fn a_word_that_is_written_is_not_the_groups() {
    for written in [false, true] {
        let mut t = Test::new([8, 8, 1]);
        let k = t.of_group(written);
        let first = t.b.make(Op::FirstLane, Ty::U32, &[k]);
        t.keep_all(&[first]);
        let p = t.finish();
        if written { in_pairs(&p) } else { as_it_stands(&p) }
    }
}

/// The number of a thread without the bits that count in its group.
#[test]
fn what_is_left_of_a_threads_number_is_the_groups() {
    for (threads, by, plain) in [([8, 8, 1], 3, true), ([8, 8, 1], 4, true), ([8, 8, 1], 2, false), ([16, 4, 1], 3, false), ([6, 8, 2], 3, false)] {
        let mut t = Test::new(threads);
        let x = t.b.input(Input::DispatchThread(0), Ty::U32);
        let y = t.b.input(Input::DispatchThread(1), Ty::U32);
        let z = t.b.input(Input::DispatchThread(2), Ty::U32);
        let (x, y) = (t.word(Op::ShiftRight, x, by), t.word(Op::ShiftRight, y, by));
        let mut all = vec![t.b.make(Op::FirstLane, Ty::U32, &[x]), t.b.make(Op::FirstLane, Ty::U32, &[y])];
        if threads[2] == 1 {
            all.push(t.b.make(Op::FirstLane, Ty::U32, &[z]));
        }
        t.keep_all(&all);
        let p = t.finish();
        if plain { as_it_stands(&p) } else { in_pairs(&p) }
    }
}

/// `if c { s[own] = n } else { s[neighbour] }`: no lane stores while another
/// reads where all have the same of `c`.
#[test]
fn arms_that_no_two_lanes_take_at_once_do_not_meet() {
    for groups in [true, false] {
        let mut t = Test::new([64, 1, 1]);
        let k = t.of_group(false);
        let when = t.has(if groups { k } else { t.n }, 32);
        let (n, seen) = (t.n, t.seen);
        let own = t.word(Op::IntMul, n, 4);
        let next = t.word(Op::Xor, own, 4 * 32);
        let j = t.b.join(n);
        t.b.choose(
            when,
            |b| b.store(whole(seen), bytes(own, 0), n),
            |b| {
                let v = b.load(whole(seen), bytes(next, 0), Ty::U32);
                b.line(Stmt::Set(j, v));
            },
        );
        let v = t.b.read(j);
        t.keep_all(&[v]);
        let p = t.finish();
        if groups { as_it_stands(&p) } else { in_pairs(&p) }
    }
}

/// Turns of a store and a read of a neighbour's. The group meets between them,
/// and where `again` also behind the read.
#[test]
fn a_meeting_in_a_loop_left_together_is_one() {
    for again in [true, false] {
        let mut t = Test::new([64, 1, 1]);
        let (n, seen) = (t.n, t.seen);
        let own = t.word(Op::IntMul, n, 4);
        let next = t.word(Op::Xor, own, 4 * 32);
        let [zero, one, three] = [0, 1, 3].map(|k| t.b.u32(k));
        let (turn, sum) = (t.b.join(zero), t.b.join(n));
        t.b.turns(|b, l| {
            let was = b.read(sum);
            b.store(whole(seen), bytes(own, 0), was);
            b.effect(Op::GroupBarrier { meets: true });
            let v = b.load(whole(seen), bytes(next, 0), Ty::U32);
            let v = b.make(Op::IntAdd, Ty::U32, &[v, was]);
            b.line(Stmt::Set(sum, v));
            if again {
                b.effect(Op::GroupBarrier { meets: true });
            }
            let k = b.read(turn);
            let k = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            b.line(Stmt::Set(turn, k));
            let done = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[three, k]);
            b.choose(done, |b| b.line(Stmt::Break(l)), |_| {});
        });
        let v = t.b.read(sum);
        t.keep_all(&[v]);
        let p = t.finish();
        if again { as_it_stands(&p) } else { in_pairs(&p) }
    }
}

/// Two views of one texture, each at the thread's own texel. Of slices they may
/// begin at different ones.
#[test]
fn the_same_texel_through_two_views_is_the_threads_own() {
    for (array, moved, plain) in [(false, false, true), (false, true, false), (true, false, false)] {
        let mut b = Build::new([8, 8, 1]);
        let shape = Shape::Texture2D { array, samples: false };
        let [to, from] = [0, 1].map(|n| b.resource(Class::Write, shape, entry(n)));
        let [x, y] = [0, 1].map(|c| b.input(Input::DispatchThread(c), Ty::U32));
        let (one, slice) = (b.u32(1), b.u32(0));
        let next = b.make(Op::IntAdd, Ty::U32, &[x, one]);
        let at = |x| Address::Texel([Some(x), Some(y), array.then_some(slice), None]);
        b.store(whole(to), at(x), y);
        let was = b.load(whole(from), at(if moved { next } else { x }), Ty::U32);
        let out = b.resource(Class::Write, Shape::Bytes, entry(2));
        let own = b.input(Input::GroupIndex, Ty::U32);
        let four = b.u32(4);
        let own = b.make(Op::IntMul, Ty::U32, &[own, four]);
        b.store(whole(out), bytes(own, 0), was);
        let p = b.finish();
        assert_eq!(threads_of(&halves_on(&p, &card())) == [8, 8, 1], plain, "array: {array}, moved: {moved}");
        assert_ne!(threads_of(&halves(&p)), [8, 8, 1]);
    }
}

/// In a group of two waves a lane reads what one of the other half of its own wave
/// stores only behind it: on the console all 64 had read by then.
#[test]
fn a_read_in_front_of_a_neighbours_store_keeps_the_wave_together() {
    for (next, plain) in [(0, true), (32, false)] {
        let mut t = Test::new([128, 1, 1]);
        let k = t.of_group(false);
        let first = t.b.make(Op::FirstLane, Ty::U32, &[k]);
        let n = t.n;
        let words = t.b.resource(Class::Write, Shape::Structured { stride: 4 }, entry(3));
        let other = if next == 0 { n } else { t.word(Op::Xor, n, next) };
        let at = |index| Address::Element { index, byte: Offset::default() };
        let was = t.b.load(whole(words), at(other), Ty::U32);
        t.b.store(whole(words), at(n), first);
        t.keep_all(&[was]);
        let p = t.finish();
        if plain { as_it_stands(&p) } else { in_pairs(&p) }
    }
}

/// Two lines that store where the other half's may have: the later one stays.
#[test]
fn the_last_of_two_stores_stays_the_last() {
    for apart in [true, false] {
        let mut t = Test::new([64, 1, 1]);
        let k = t.of_group(false);
        let first = t.b.make(Op::FirstLane, Ty::U32, &[k]);
        let n = t.n;
        let words = t.b.resource(Class::Write, Shape::Structured { stride: 4 }, entry(3));
        let other = if apart { n } else { t.word(Op::Xor, n, 32) };
        let at = |index| Address::Element { index, byte: Offset::default() };
        t.b.store(whole(words), at(n), first);
        t.b.store(whole(words), at(other), n);
        let p = t.finish();
        if apart { as_it_stands(&p) } else { in_pairs(&p) }
    }
}
