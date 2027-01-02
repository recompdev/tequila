use super::*;
use crate::write::dxil::format::{Bin, Pred, Ty};

/// A module with an open first block, a condition and a number.
fn start() -> (Module, V, V, Ty) {
    let mut m = Module::default();
    let first = m.new_block();
    m.begin(first);
    let i32 = m.int(32);
    let one = m.i32(1);
    let n = m.bin(Bin::Add, one, one);
    let yes = m.cmp(Pred::Eq, n, one);
    (m, yes, n, i32)
}

fn jump(m: &mut Module, block: Block, to: Block) {
    m.begin(block);
    m.end(Term::Br(to));
}

fn shortened(mut m: Module) -> String {
    m.verify().expect("the module is right before");
    m.shorten();
    m.verify().expect("and after");
    m.serialise(false).expect("and has numbers for its lines");
    m.listing()
}

/// A loop with two ends that meet in a block with a phi, which goes on to the
/// exit. `twice`: a line of that block reads the phi too.
fn two_ends(twice: bool) -> String {
    let (mut m, yes, n, i32) = start();
    let [head, second, latch, meet, exit] = [(); 5].map(|()| m.new_block());
    let before = m.current();
    m.end(Term::CondBr(yes, head, exit));
    m.begin(head);
    let turn = m.phi(i32);
    let next = m.bin(Bin::Mul, turn, n);
    m.set_phi(turn, &[(n, before), (next, latch)]);
    m.end(Term::CondBr(yes, meet, second));
    m.begin(second);
    let less = m.bin(Bin::Sub, next, n);
    m.end(Term::CondBr(yes, meet, latch));
    jump(&mut m, latch, head);
    m.begin(meet);
    let x = m.phi(i32);
    m.set_phi(x, &[(next, head), (less, second)]);
    if twice {
        m.bin(Bin::Add, x, x);
    }
    m.end(Term::Br(exit));
    m.begin(exit);
    let y = m.phi(i32);
    m.set_phi(y, &[(n, before), (x, meet)]);
    m.bin(Bin::Add, y, y);
    m.end(Term::Ret);
    shortened(m)
}

/// The jump back stays a block of its own, though nothing else is in it.
#[test]
fn the_ways_out_of_a_loop_go_straight_to_the_exit() {
    let short = two_ends(false);
    let ways = |s: &str| short.matches(s).count();
    assert_eq!((ways("Phi"), ways("\nb"), ways("  go ")), (2, 4, 1), "{short}");
}

#[test]
fn a_block_that_does_more_stays() {
    let short = two_ends(true);
    assert_eq!((short.matches("Phi").count(), short.matches("\nb").count()), (3, 5), "{short}");
}

/// Which end it was is told by where it comes from, without the empty arms.
#[test]
fn an_exit_that_asks_which_end_it_was_gets_the_answers_from_the_loop() {
    let (mut m, yes, n, i32) = start();
    let [head, latch, back, a, b, exit] = [(); 6].map(|()| m.new_block());
    m.end(Term::Br(head));
    m.begin(head);
    m.bin(Bin::Add, n, n);
    m.end(Term::CondBr(yes, a, latch));
    m.begin(latch);
    m.end(Term::CondBr(yes, b, back));
    jump(&mut m, back, head);
    jump(&mut m, a, exit);
    jump(&mut m, b, exit);
    m.begin(exit);
    let x = m.phi(i32);
    let (seven, nine) = (m.i32(7), m.i32(9));
    m.set_phi(x, &[(seven, a), (nine, b)]);
    m.end(Term::Ret);
    let short = shortened(m);
    assert!(short.contains("Phi 7 b1, 9 b2\n"), "{short}");
}

/// `if yes { x = 7 } else { x = 9 }`: the join asks which way it was, so one of
/// the two empty arms stays in a loop too (`turns`); in none both do.
#[test]
fn of_two_empty_arms_one_goes_in_a_loop() {
    let of = |turns: bool| {
        let (mut m, yes, n, i32) = start();
        let [head, a, b, join, back, exit] = [(); 6].map(|()| m.new_block());
        m.end(Term::Br(head));
        m.begin(head);
        m.bin(Bin::Add, n, n);
        m.end(Term::CondBr(yes, a, b));
        jump(&mut m, a, join);
        jump(&mut m, b, join);
        m.begin(join);
        let x = m.phi(i32);
        let (seven, nine) = (m.i32(7), m.i32(9));
        m.set_phi(x, &[(seven, a), (nine, b)]);
        m.bin(Bin::Mul, x, n);
        m.end(Term::CondBr(yes, exit, back));
        m.begin(back);
        m.bin(Bin::Sub, n, n);
        m.end(Term::Br(if turns { head } else { exit }));
        m.begin(exit);
        m.end(Term::Ret);
        shortened(m)
    };
    assert!(of(true).contains("  if %1 b3 else b2\nb2:\n  go b3\nb3:\n  %3 = Phi 7 b1, 9 b2\n"), "{}", of(true));
    assert!(of(false).contains("  %3 = Phi 7 b2, 9 b3\n"), "{}", of(false));
}
