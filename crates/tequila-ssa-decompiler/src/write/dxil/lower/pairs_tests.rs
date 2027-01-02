// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::super::turns;
use super::*;
use crate::build::{Build, bytes, entry, whole};
use crate::clean::*;
use crate::run::{Memory, run as compute, run_by_waves};
use crate::savings::Savings;
use crate::write::dxil::Waves;

#[path = "pairs/tests/apart.rs"]
mod apart;
#[path = "pairs/tests/meet.rs"]
mod meet;

/// A card whose waves have 32 lanes, none with 64, and every program with a
/// question in pairs.
const CARD: Options = Options {
    waves: Waves { least: 32, most: 32, name_32: false },
    threads_in_quads: false,
    threads_in_line: false,
    savings: Savings::NONE,
    ..crate::write::dxil::tests::OPTIONS
};

/// Groups of one wave, whole and not, of two, and of one whole and one short.
const GROUPS: [[u32; 3]; 6] = [[64, 1, 1], [8, 8, 1], [4, 4, 8], [6, 8, 1], [33, 1, 1], [10, 10, 1]];

fn count(threads: [u32; 3]) -> u32 {
    threads.iter().product()
}

/// What a program gets that stores words, and what else the tests ask of.
struct Test {
    b: Build,
    out: ResourceId,
    seen: ResourceId,
    /// The thread's number.
    n: Value,
    places: u32,
}

impl Test {
    fn new(threads: [u32; 3]) -> Self {
        let mut b = Build::new(threads);
        let out = b.resource(Class::Write, Shape::Bytes, entry(0));
        let seen = b.resource(Class::Write, Shape::Bytes, entry(1));
        let n = b.input(Input::GroupIndex, Ty::U32);
        Test { b, out, seen, n, places: 0 }
    }

    fn word(&mut self, op: Op, a: Value, k: u32) -> Value {
        let k = self.b.u32(k);
        self.b.make(op, Ty::U32, &[a, k])
    }

    /// Whether `a & mask` is not 0.
    fn has(&mut self, a: Value, mask: u32) -> Value {
        let bits = self.word(Op::And, a, mask);
        let zero = self.b.u32(0);
        self.b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[bits, zero])
    }

    /// The thread's own word, one more each time.
    fn keep(&mut self, v: Value) {
        let v = match self.b.p.ty(v).scalar {
            Scalar::Bool => {
                let [one, zero] = [1, 0].map(|k| self.b.u32(k));
                self.b.make(Op::Select, Ty::U32, &[v, one, zero])
            }
            Scalar::U32 => v,
            _ => self.b.make(Op::Bits, Ty::U32, &[v]),
        };
        let at = self.word(Op::IntMul, self.n, 4 * 64);
        self.b.store(whole(self.out), bytes(at, 4 * self.places), v);
        self.places += 1;
        assert!(self.places <= 64);
    }

    /// Every question to the wave there is.
    fn asks(&mut self) {
        let n = self.n;
        let odd = self.has(n, 5);
        let mixed = self.word(Op::IntMul, n, 0x9E37_79B1);
        let small = self.word(Op::And, n, 0xFF);
        let float = self.b.make(Op::UnsignedToFloat, Ty::F32, &[small]);
        let less = self.b.f32(-20.0);
        let float = self.b.make(Op::FloatAdd, Ty::F32, &[float, less]);
        let [five, forty, far] = [5, 40, 70].map(|k| self.b.u32(k));
        let mut all = vec![
            self.b.make(Op::LaneIndex, Ty::U32, &[]),
            self.b.make(Op::IsFirstLane, Ty::BOOL, &[]),
            self.b.make(Op::AnyLane, Ty::BOOL, &[odd]),
            self.b.make(Op::FirstLane, Ty::U32, &[mixed]),
            self.b.make(Op::FirstLane, Ty::BOOL, &[odd]),
            self.b.make(Op::LaneSwizzle { and: 0x1F, or: 0, xor: 3 }, Ty::U32, &[n]),
        ];
        for op in [Op::CountBelow, Op::CountLanes, Op::Ballot(0), Op::Ballot(1)] {
            all.push(self.b.make(op, Ty::U32, &[odd]));
        }
        for how in [Scan::IntAdd, Scan::UnsignedMin, Scan::UnsignedMax, Scan::SignedMin, Scan::SignedMax, Scan::And, Scan::Or, Scan::Xor] {
            all.push(self.b.make(Op::Reduce(how), Ty::U32, &[mixed]));
        }
        for how in [Scan::FloatAdd, Scan::FloatMin, Scan::FloatMax] {
            all.push(self.b.make(Op::Reduce(how), Ty::F32, &[float]));
        }
        all.push(self.b.make(Op::ScanBelow(Scan::IntAdd), Ty::U32, &[mixed]));
        all.push(self.b.make(Op::ScanBelow(Scan::FloatAdd), Ty::F32, &[float]));
        let other = self.word(Op::Xor, n, 0x21);
        for lane in [five, forty, far, other] {
            all.push(self.b.make(Op::LaneRuns, Ty::BOOL, &[lane]));
            all.push(self.b.make(Op::LaneAt, Ty::U32, &[mixed, lane]));
        }
        all.into_iter().for_each(|v| self.keep(v));
    }

    fn finish(self) -> Clean {
        let p = self.b.finish();
        check::check(&p).unwrap();
        p
    }
}

fn stored(p: &Clean) -> Memory {
    let Stage::Compute { threads } = p.stage else { panic!() };
    // The word behind each thread's in the second view is any.
    let words = 64 * 128;
    let mut m = Memory { buffers: vec![vec![0; words], (0..words as u32).map(|k| k * 7).collect()], ..Memory::default() };
    assert!(count(threads) <= 128);
    compute(p, [2, 1, 1], &mut m).unwrap();
    m
}

fn halves(p: &Clean) -> Clean {
    halves_on(p, &CARD)
}

fn halves_on(p: &Clean, card: &Options) -> Clean {
    let mut after = p.clone();
    run(&mut after, card).unwrap();
    check::check(&after).unwrap_or_else(|e| panic!("{e} {}", text::print(&after)));
    assert_eq!(after.wave, 32);
    after
}

/// The program in pairs gives what it gives in waves of 64, and so it does in
/// waves of 32 that meet, where it has that form.
fn same(p: &Clean) -> Clean {
    meet::met(p);
    let after = halves(p);
    let Stage::Compute { threads } = p.stage else { panic!() };
    let all = count(threads);
    assert_eq!(after.stage, Stage::Compute { threads: [all / 64 * 32 + (all % 64).min(32), 1, 1] });
    let (a, b) = (stored(p), stored(&after));
    assert!(a == b, "{threads:?}\n{}\n{}", text::print(p), text::print(&after));
    assert!(a.buffers[0].iter().any(|&w| w != 0));
    after
}

fn threads_of(p: &Clean) -> [u32; 3] {
    p.stage.threads().unwrap()
}

#[test]
fn a_small_group_is_one_wave_there_and_here() {
    let mut t = Test::new([8, 4, 1]);
    t.asks();
    let p = t.finish();
    let after = halves(&p);
    assert_eq!(after, Clean { wave: 32, ..p.clone() });
    assert_eq!(stored(&p), stored(&after));
}

#[test]
fn a_card_with_waves_of_64_keeps_the_program() {
    let mut t = Test::new([8, 8, 1]);
    t.asks();
    let mut p = t.finish();
    let before = p.clone();
    run(&mut p, &crate::write::dxil::tests::OPTIONS).unwrap();
    assert_eq!(p, before);
}

/// A question that no line asks any more asks nothing.
#[test]
fn a_program_that_asks_nothing_runs_as_it_stands() {
    for threads in GROUPS {
        let mut t = Test::new(threads);
        t.b.p.values.push(Def {
            op: Op::LaneIndex,
            ty: Ty::U32,
            args: [Value::NONE; 4],
            uniform: false,
            precise: false,
            place: u32::MAX,
        });
        t.keep(t.n);
        let p = t.finish();
        assert!(p.looks_across());
        let after = halves(&p);
        assert!(!after.looks_across());
        assert_eq!((threads_of(&after), &after.bodies), (threads, &p.bodies));
    }
}

/// `if some lane has c { x; if c { .. } }`, and with `beside` a store next to
/// the inner branch, which the lanes without `c` make too.
fn vote(threads: [u32; 3], beside: bool) -> Clean {
    let mut t = Test::new(threads);
    let (n, seen) = (t.n, t.seen);
    let j = t.b.join(n);
    let c = t.has(n, 0x20);
    let any = t.b.make(Op::AnyLane, Ty::BOOL, &[c]);
    let four = t.word(Op::IntMul, n, 4);
    t.b.choose(
        any,
        |b| {
            let three = b.u32(3);
            let more = b.make(Op::IntMul, Ty::U32, &[n, three]);
            if beside {
                b.store(whole(seen), bytes(four, 0), more);
            }
            b.choose(
                c,
                |b| {
                    let sum = b.make(Op::IntAdd, Ty::U32, &[n, more]);
                    b.line(Stmt::Set(j, sum));
                },
                |_| {},
            );
        },
        |_| {},
    );
    let v = t.b.read(j);
    t.keep(v);
    t.finish()
}

/// A vote that only spares a branch is asked of the wave there is. The lanes
/// with `c` are the upper 32 of a group: of two waves of 32 one has none and
/// leaves the branch out, which the wave of 64 runs for nothing.
#[test]
fn a_vote_that_only_saves_work_asks_nothing() {
    for threads in GROUPS {
        let p = vote(threads, false);
        let after = halves(&p);
        assert!(after.looks_across());
        assert_eq!((threads_of(&after), &after.bodies), (threads, &p.bodies));
        assert!(stored(&p) == stored(&after), "{threads:?}");
    }
}

/// With a store beside the branch the lanes without `c` do something there:
/// the vote is the whole wave's.
#[test]
fn a_vote_that_lets_others_work_is_the_waves() {
    for threads in GROUPS.into_iter().filter(|&t| count(t) > 32) {
        let p = vote(threads, true);
        let after = same(&p);
        assert_ne!(&after.bodies, &p.bodies);
    }
}

/// A store of its own, then a read of a neighbour's, in group memory or not;
/// `meet`: the group meets between them.
fn neighbour(threads: [u32; 3], group: bool, meet: bool, read_first: bool) -> Clean {
    let mut t = Test::new(threads);
    t.b.p.group_bytes = if group { 4 * 128 + 4 } else { 0 };
    let on = (!group).then(|| whole(t.seen));
    let own = t.word(Op::IntMul, t.n, 4);
    let next = t.word(Op::Xor, own, 4 * 32);
    let word = t.word(Op::IntAdd, t.n, 100);
    let read = |t: &mut Test| {
        let v = t.b.load(on, bytes(next, 0), Ty::U32);
        t.keep(v);
    };
    if read_first {
        read(&mut t);
    } else {
        t.b.store(on, bytes(own, 0), word);
    }
    if meet {
        t.b.effect(Op::GroupBarrier { meets: true });
    }
    if read_first {
        t.b.store(on, bytes(own, 0), word);
    } else {
        read(&mut t);
    }
    t.keep(word);
    t.finish()
}

#[test]
fn lanes_that_see_each_others_stores_stay_in_step() {
    for (group, read_first) in [(true, false), (true, true), (false, false), (false, true)] {
        let apart = neighbour([64, 1, 1], group, false, read_first);
        same(&apart);
        // Where they meet, waves of 32 do.
        let met = neighbour([64, 1, 1], group, true, read_first);
        let after = halves(&met);
        assert_eq!(after.bodies, met.bodies);
    }
    // The waves of a larger group read and store in any order anyway.
    let p = neighbour([128, 1, 1], false, false, true);
    assert_eq!(halves(&p).bodies, p.bodies);
    same(&neighbour([128, 1, 1], false, false, false));
}

/// The test sees the order of the lanes: with one half of the wave behind the
/// other the program gives something else.
#[test]
fn the_step_shows() {
    let p = neighbour([64, 1, 1], false, false, true);
    let words = || Memory { buffers: vec![vec![0; 8192], (0..8192).collect()], ..Memory::default() };
    let (mut a, mut b) = (words(), words());
    run_by_waves(&p, 64, &mut a).unwrap();
    run_by_waves(&p, 32, &mut b).unwrap();
    assert_ne!(a, b);
}

/// `t[own] = f(t[own])`: no lane sees another's.
#[test]
fn a_texel_of_its_own_is_nobody_elses() {
    for (moved, plain) in [(false, true), (true, false)] {
        let mut b = Build::new([8, 8, 1]);
        let out = b.resource(Class::Write, Shape::Texture2D { array: false, samples: false }, entry(0));
        let [x, y] = [0, 1].map(|c| b.input(Input::DispatchThread(c), Ty::U32));
        let one = b.u32(1);
        // One way for the read, one for the store, or one for both.
        let next = b.make(Op::IntAdd, Ty::U32, &[x, one]);
        let at = |x| Address::Texel([Some(x), Some(y), None, None]);
        let was = b.load(whole(out), at(if moved { next } else { x }), Ty::U32);
        let more = b.make(Op::IntAdd, Ty::U32, &[was, one]);
        b.store(whole(out), at(x), more);
        let p = b.finish();
        assert_eq!(threads_of(&halves(&p)) == [8, 8, 1], plain);
    }
}

#[test]
fn the_wave_answers_as_one() {
    for threads in GROUPS {
        let mut t = Test::new(threads);
        t.asks();
        same(&t.finish());
    }
}

/// Each question once more where only some of the lanes ask it: those of both
/// halves, of the lower, of the upper, and one lane.
#[test]
fn the_wave_answers_the_lanes_that_ask() {
    for threads in GROUPS {
        for mask in [2, 32, 0x18] {
            for other in [false, true] {
                let mut t = Test::new(threads);
                let when = t.has(t.n, mask);
                let mut ask = |b: &mut Build| {
                    let mut inner = Test { b: std::mem::replace(b, Build::new([1; 3])), ..Test::new([1; 3]) };
                    (inner.out, inner.seen, inner.n) = (t.out, t.seen, t.n);
                    inner.asks();
                    *b = inner.b;
                };
                if other { t.b.choose(when, |_| {}, &mut ask) } else { t.b.choose(when, &mut ask, |_| {}) }
                same(&t.finish());
            }
        }
    }
}

/// The value of a branch, of a branch in it and of none, and stores in them.
#[test]
fn a_branch_is_run_by_the_lanes_it_is_for() {
    for threads in GROUPS {
        let mut t = Test::new(threads);
        let (n, seen) = (t.n, t.seen);
        let j = t.b.join(n);
        let [low, high, third] = [1, 32, 4].map(|m| t.has(n, m));
        let four = t.word(Op::IntMul, n, 4);
        t.b.choose(
            low,
            |b| {
                let sum = b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[n]);
                b.line(Stmt::Set(j, sum));
                b.choose(
                    high,
                    |b| {
                        let of = b.load(whole(seen), bytes(four, 1024), Ty::U32);
                        let sum = b.make(Op::IntAdd, Ty::U32, &[of, sum]);
                        let first = b.make(Op::FirstLane, Ty::U32, &[sum]);
                        let sum = b.make(Op::IntAdd, Ty::U32, &[sum, first]);
                        b.line(Stmt::Set(j, sum));
                    },
                    |b| b.store(whole(seen), bytes(four, 0), sum),
                );
            },
            |b| {
                b.choose(third, |b| b.store(whole(seen), bytes(four, 0), n), |_| {});
                let of = b.load(whole(seen), bytes(four, 2048), Ty::U32);
                b.line(Stmt::Set(j, of));
            },
        );
        let v = t.b.read(j);
        t.keep(v);
        same(&t.finish());
    }
}

/// Lanes that take turns by what they have: each turn is one for the wave.
#[test]
fn lanes_leave_a_loop_one_by_one() {
    for threads in GROUPS {
        for (skips, ends) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut t = Test::new(threads);
            let n = t.n;
            let of = t.word(Op::UnsignedRem, n, 7);
            let zero = t.b.u32(0);
            let (one, two, last) = (t.b.u32(1), t.b.u32(2), t.b.u32(5));
            let (turn, sum) = (t.b.join(zero), t.b.join(zero));
            let own = t.word(Op::IntMul, n, 4);
            let seen = t.seen;
            t.b.turns(|b, l| {
                let k = b.read(turn);
                let next = b.make(Op::IntAdd, Ty::U32, &[k, one]);
                b.line(Stmt::Set(turn, next));
                let first = b.make(Op::FirstLane, Ty::U32, &[of]);
                let mine = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[first, of]);
                if skips {
                    let again = b.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[k, two]);
                    let bit = b.make(Op::And, Ty::U32, &[n, two]);
                    let odd = b.make(Op::Compare(Compare::IntNe), Ty::BOOL, &[bit, zero]);
                    let again = b.make(Op::BoolAnd, Ty::BOOL, &[again, odd]);
                    b.choose(again, |b| b.line(Stmt::Continue(l)), |_| {});
                }
                let was = b.read(sum);
                let now = b.make(Op::CountLanes, Ty::U32, &[mine]);
                let now = b.make(Op::IntAdd, Ty::U32, &[was, now]);
                b.line(Stmt::Set(sum, now));
                if ends {
                    let ended = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[of, last]);
                    let ended = b.make(Op::BoolAnd, Ty::BOOL, &[ended, mine]);
                    b.choose(
                        ended,
                        |b| {
                            b.store(whole(seen), bytes(own, 0), now);
                            b.line(Stmt::Return);
                        },
                        |_| {},
                    );
                }
                b.choose(
                    mine,
                    |b| {
                        let all = b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[n]);
                        let all = b.make(Op::IntAdd, Ty::U32, &[all, now]);
                        b.line(Stmt::Set(sum, all));
                        b.line(Stmt::Break(l));
                    },
                    |_| {},
                );
            });
            for j in [turn, sum] {
                let v = t.b.read(j);
                t.keep(v);
            }
            same(&t.finish());
        }
    }
}

/// Loops in each other, the outer one left from the inner one.
#[test]
fn a_lane_leaves_two_loops_at_once() {
    for threads in GROUPS {
        let mut t = Test::new(threads);
        let n = t.n;
        let (zero, one, bound) = (t.b.u32(0), t.b.u32(1), t.b.u32(3));
        let limit = t.word(Op::And, n, 15);
        let (sum, outer) = (t.b.join(zero), t.b.join(zero));
        t.b.turns(|b, out| {
            let inner = b.join(zero);
            b.turns(|b, l| {
                let was = b.read(sum);
                let yes = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[limit, was]);
                b.choose(yes, |b| b.line(Stmt::Break(out)), |_| {});
                let here = b.make(Op::FirstLane, Ty::U32, &[n]);
                let odd = b.make(Op::And, Ty::U32, &[here, one]);
                let more = b.make(Op::IntAdd, Ty::U32, &[odd, one]);
                let now = b.make(Op::IntAdd, Ty::U32, &[was, more]);
                b.line(Stmt::Set(sum, now));
                let k = b.read(inner);
                let k = b.make(Op::IntAdd, Ty::U32, &[k, one]);
                b.line(Stmt::Set(inner, k));
                let done = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[bound, k]);
                b.choose(done, |b| b.line(Stmt::Break(l)), |_| {});
            });
            let k = b.read(outer);
            let k = b.make(Op::IntAdd, Ty::U32, &[k, one]);
            b.line(Stmt::Set(outer, k));
        });
        for j in [sum, outer] {
            let v = t.b.read(j);
            t.keep(v);
        }
        t.asks();
        same(&t.finish());
    }
}

/// A loop all lanes leave together stays one loop, with one count.
#[test]
fn a_loop_of_the_whole_wave_stays_one() {
    let mut t = Test::new([8, 8, 1]);
    let n = t.n;
    let (zero, one, six) = (t.b.u32(0), t.b.u32(1), t.b.u32(6));
    let (turn, sum) = (t.b.join(zero), t.b.join(n));
    t.b.turns(|b, l| {
        let k = b.read(turn);
        let done = b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[six, k]);
        b.choose(done, |b| b.line(Stmt::Break(l)), |_| {});
        let was = b.read(sum);
        let all = b.make(Op::Reduce(Scan::Xor), Ty::U32, &[was]);
        let now = b.make(Op::IntAdd, Ty::U32, &[was, all]);
        b.line(Stmt::Set(sum, now));
        let k = b.make(Op::IntAdd, Ty::U32, &[k, one]);
        b.line(Stmt::Set(turn, k));
    });
    let v = t.b.read(sum);
    t.keep(v);
    let after = same(&t.finish());
    // The count, and the sum of each half.
    assert_eq!(after.joins.iter().filter(|&&ty| ty == Ty::BOOL).count(), 0, "{}", text::print(&after));
}

/// A ticket for each lane that has something: the first one takes them all.
#[test]
fn a_list_grows_in_the_order_of_the_lanes() {
    for threads in GROUPS {
        let mut t = Test::new(threads);
        let (n, seen) = (t.n, t.seen);
        let wants = t.has(n, 0x25);
        let count = t.b.make(Op::CountLanes, Ty::U32, &[wants]);
        let below = t.b.make(Op::CountBelow, Ty::U32, &[wants]);
        let first = t.b.make(Op::IsFirstLane, Ty::BOOL, &[]);
        let zero = t.b.u32(0);
        let from = t.b.join(zero);
        t.b.choose(
            first,
            |b| {
                let old = b.atomic(whole(seen), bytes(None, 0), Atomic::Add, count, None);
                b.line(Stmt::Set(from, old));
            },
            |_| {},
        );
        let from = t.b.read(from);
        let from = t.b.make(Op::FirstLane, Ty::U32, &[from]);
        let at = t.b.make(Op::IntAdd, Ty::U32, &[from, below]);
        t.b.choose(wants, |b| {
            let four = b.u32(4);
            let at = b.make(Op::IntMul, Ty::U32, &[at, four]);
            b.store(whole(seen), bytes(at, 64), n);
        }, |_| {});
        t.keep(at);
        same(&t.finish());
    }
}

/// The partner in the quad had the value though it is elsewhere now, or never
/// had it.
#[test]
fn a_neighbour_answers_for_its_own_half() {
    for (mask, inside) in [(1, false), (32, false), (0x24, false), (32, true), (0x24, true)] {
        let mut t = Test::new([8, 8, 1]);
        let n = t.n;
        let when = t.has(n, mask);
        let v = t.word(Op::IntMul, n, 3);
        let zero = t.b.u32(0);
        let j = t.b.join(zero);
        t.b.choose(
            when,
            |b| {
                let all = b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[n]);
                let v = if inside { b.make(Op::IntAdd, Ty::U32, &[v, all]) } else { v };
                let other = b.make(Op::QuadSwizzle(0b10_11_00_01), Ty::U32, &[v]);
                let other = b.make(Op::IntAdd, Ty::U32, &[other, all]);
                b.line(Stmt::Set(j, other));
            },
            |_| {},
        );
        let v = t.b.read(j);
        t.keep(v);
        same(&t.finish());
    }
}

/// In one wave of the card the lanes are in step; in a larger group the
/// meeting stays what it was.
#[test]
fn a_meeting_in_a_branch() {
    for (threads, meets) in [([64, 1, 1], false), ([128, 1, 1], true)] {
        let mut t = Test::new(threads);
        t.b.p.group_bytes = 512;
        let n = t.n;
        let own = t.word(Op::IntMul, n, 4);
        let other = t.word(Op::Xor, own, 4 * 32);
        // Every lane goes in, which the program does not show.
        let some = t.has(n, 0);
        let zero = t.b.u32(0);
        let j = t.b.join(zero);
        t.b.choose(
            some,
            |_| {},
            |b| {
                b.store(None, bytes(own, 0), n);
                b.effect(Op::GroupBarrier { meets: true });
                let v = b.load(None, bytes(other, 0), Ty::U32);
                b.line(Stmt::Set(j, v));
            },
        );
        let all = t.b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[n]);
        t.keep(all);
        let v = t.b.read(j);
        t.keep(v);
        let after = same(&t.finish());
        let mut found = vec![];
        each_line(&after, after.main, &mut |s| {
            if let Stmt::Do(v) = s
                && let Op::GroupBarrier { meets } = after.def(v).op
            {
                found.push(meets);
            }
        });
        assert_eq!(found, [meets]);
    }
}

/// A walk that asks the wave between its ray and its end: the ray of a lane
/// that is off meets nobody, so that the query has one on every way.
#[test]
fn a_ray_is_there_wherever_it_is_asked_for() {
    let mut t = Test::new([64, 1, 1]);
    let scene = t.b.resource(Class::Read, Shape::Scene, entry(2));
    let when = t.has(t.n, 32);
    let (mask, zero) = (t.b.u32(0xFF), t.b.f32(0.0));
    t.b.choose(
        when,
        |b| {
            let what = What::Trace(Trace { query: Query(0), flags: 0, more: None, mask, ray: [zero; 8], limit: None });
            let v = b.access(Some(whole(scene)), Address::Whole, what, Ty::U32);
            b.line(Stmt::Do(v));
            let all = b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[mask]);
            b.make(Op::Proceed(Query(0)), Ty::BOOL, &[]);
            b.store(whole(ResourceId(0)), bytes(None, 0), all);
        },
        |_| {},
    );
    let after = halves(&t.finish());
    let of = |b: Body| {
        let traces = |s: &&Stmt| matches!(s, Stmt::Do(v) if matches!(after.def(*v).op, Op::Access(a) if matches!(after.access(a).what, What::Trace(_))));
        after.body(b).iter().filter(traces).count()
    };
    let Some(Stmt::If { then, .. }) = after.body(after.main).iter().find(|s| matches!(s, Stmt::If { .. })) else { panic!() };
    assert_eq!(of(*then), 2, "{}", text::print(&after));
    let masks: Vec<Op> = after.accesses.iter().filter_map(|a| if let What::Trace(t) = a.what { Some(after.def(t.mask).op) } else { None }).collect();
    assert_eq!(masks, [Op::Select; 2]);
}

/// Lanes leave a march one by one, and some stay to its end: it is not cut
/// short where the pair's lines do not show the end.
#[test]
fn a_loop_that_lanes_leave_one_by_one_keeps_its_end() {
    for threads in [[64, 1, 1], [33, 1, 1]] {
        // 5005 is word 715 of what the program reads.
        for (most_turns, read) in [(100, false), (4097, false), (10_000, false), (5005, true)] {
            let mut t = Test::new(threads);
            let n = t.n;
            let [zero, one, four, seven] = [0, 1, 4, 7].map(|k| t.b.u32(k));
            // One that is read has the limit of a loop this small.
            let most = if read { t.b.load(whole(t.seen), bytes(None, 4 * 715), Ty::U32) } else { t.b.u32(most_turns) };
            let bits = t.b.make(Op::And, Ty::U32, &[n, seven]);
            // Every eighth lane, of both halves, is in it to the end.
            let stays = t.b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[bits, four]);
            let own = t.word(Op::IntMul, n, 61);
            let own = t.b.make(Op::Select, Ty::U32, &[stays, most, own]);
            let (turn, sum) = (t.b.join(zero), t.b.join(zero));
            t.b.turns(|b, l| {
                let (k, was) = (b.read(turn), b.read(sum));
                let k = b.make(Op::IntAdd, Ty::U32, &[k, one]);
                b.line(Stmt::Set(turn, k));
                // What the halves ask each other keeps them in one loop.
                let with = b.make(Op::Reduce(Scan::IntAdd), Ty::U32, &[n]);
                let now = b.make(Op::IntAdd, Ty::U32, &[was, with]);
                b.line(Stmt::Set(sum, now));
                let [done, left] = [most, own].map(|at| b.make(Op::Compare(Compare::UnsignedLe), Ty::BOOL, &[at, k]));
                let done = b.make(Op::BoolOr, Ty::BOOL, &[done, left]);
                b.choose(done, |b| b.line(Stmt::Break(l)), |_| {});
            });
            for j in [turn, sum] {
                let v = t.b.read(j);
                t.keep(v);
            }
            let p = t.finish();
            let limit = turns::loops(&p)[0].most;
            assert_eq!(limit, if read { 1 << 16 } else { most_turns });
            let mut after = p.clone();
            assert_eq!(run(&mut after, &CARD).unwrap().limits, [(Loop(0), limit)]);
            assert_eq!(turns::loops(&after)[0].ends, turns::By::Unknown);
            turns::run(&mut after, &[(Loop(0), limit)]);
            check::check(&after).unwrap();
            assert!(turns::ended(&after).unwrap()[0] >= limit);
            let (a, b) = (stored(&p), stored(&after));
            assert_eq!(a.buffers[0][4 * 64], most_turns);
            assert!(a == b, "{most_turns}, {threads:?}\n{}", text::print(&after));
        }
    }
}
