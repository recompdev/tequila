use super::*;
use crate::write::dxil::format::{Bin, Cast, Pred, Rmw, Ty};

/// A module with an open first block, and the condition and number it begins
/// with.
fn start() -> (Module, V, V, Ty) {
    let mut m = Module::default();
    let first = m.new_block();
    m.begin(first);
    let i32 = m.int(32);
    let one = m.i32(1);
    let n = m.bin(Bin::Add, one, one);
    let yes = m.cmp(crate::write::dxil::format::Pred::Eq, n, one);
    (m, yes, n, i32)
}

/// `if yes { x = n + n }` and a join behind it; `ways` gives its phi.
fn diamond(ways: impl Fn(V, V, Block, Block) -> Vec<(V, Block)>, uses_arm: bool) -> Result<(), &'static str> {
    let (mut m, yes, n, i32) = start();
    let (first, arm, join) = (m.current(), m.new_block(), m.new_block());
    m.end(Term::CondBr(yes, arm, join));
    m.begin(arm);
    let x = m.bin(Bin::Add, n, n);
    m.end(Term::Br(join));
    m.begin(join);
    let phi = m.phi(i32);
    m.set_phi(phi, &ways(n, x, first, arm));
    m.bin(Bin::Mul, phi, if uses_arm { x } else { n });
    m.end(Term::Ret);
    m.verify().map_err(|f| f.what)
}

#[test]
fn a_join_has_one_value_that_arrives_for_each_way() {
    assert_eq!(diamond(|n, x, first, arm| vec![(n, first), (x, arm)], false), Ok(()));
    let fault = |ways: fn(V, V, Block, Block) -> Vec<(V, Block)>| diamond(ways, false).unwrap_err();
    assert_eq!(fault(|n, _, first, _| vec![(n, first)]), "a join without one value for each way in");
    assert_eq!(fault(|n, x, first, arm| vec![(x, first), (n, arm)]), "a join of a value that does not reach its way in");
}

#[test]
fn a_value_of_an_arm_is_not_seen_behind_it() {
    let seen = diamond(|n, x, first, arm| vec![(n, first), (x, arm)], true);
    assert_eq!(seen, Err("a value used where its definition does not reach"));
}

#[test]
fn a_block_nothing_leads_to_and_one_never_written_are_found() {
    let (mut m, ..) = start();
    m.end(Term::Ret);
    let lost = m.new_block();
    m.begin(lost);
    m.end(Term::Ret);
    assert_eq!(m.verify().unwrap_err().what, "a block nothing leads to");
    let (mut m, ..) = start();
    let missing = m.new_block();
    m.end(Term::Br(missing));
    assert_eq!(m.verify().unwrap_err().what, "a branch to a block that was never written");
}

#[test]
fn an_id_nobody_gave_is_a_fault_with_a_name() {
    let nobody = "a value nobody made";
    for lost in [V::Const(u32::MAX), V::Inst(u32::MAX), V::Global(9), V::Func(9)] {
        // What is made of it has no type either, and is no panic.
        let uses: [fn(&mut Module, V, V, V); 7] = [
            |m, v, n, _| _ = m.bin(Bin::Add, v, n),
            |m, v, n, _| _ = m.cmp(crate::write::dxil::format::Pred::Eq, n, v),
            |m, v, n, yes| _ = m.select(yes, n, v),
            |m, v, _, _| _ = m.extract(v, 1),
            |m, v, n, _| _ = m.element(v, n),
            |m, v, _, _| _ = m.load(v),
            |m, v, n, _| {
                let t = m.type_of(v);
                let f = m.function("f", t, &[t], None);
                let made = m.call(f, &[v]);
                m.bin(Bin::Add, made, n);
            },
        ];
        for make in uses {
            let (mut m, yes, n, _) = start();
            make(&mut m, lost, n, yes);
            m.end(Term::Ret);
            assert_eq!(m.verify().unwrap_err().what, nobody, "{lost:?}");
        }
        assert_eq!(diamond(|n, _, first, arm| vec![(n, first), (lost, arm)], false), Err(nobody));
        let (mut m, ..) = start();
        let next = m.new_block();
        m.end(Term::CondBr(lost, next, next));
        m.begin(next);
        m.end(Term::Ret);
        assert_eq!(m.verify().unwrap_err().what, nobody);
    }
}

/// What a line of its own kind and of the right types is, and what is said of it
/// where one operand has another type.
#[test]
fn an_operand_of_another_type_is_a_fault_with_a_name() {
    // A module whose last line `make` writes, straight into the list: the
    // functions that make a line ask for the types themselves in a test build.
    let fault = |make: &dyn Fn(&mut Module, V, V) -> (Ty, Op)| {
        let (mut m, yes, n, _) = start();
        let (ty, op) = make(&mut m, yes, n);
        m.insts.push(Inst { ty, op });
        m.end(Term::Ret);
        m.verify().map_err(|f| f.what)
    };
    let half = |m: &mut Module| {
        let f32 = m.float();
        (f32, m.float_const(f32, 0x3F00_0000))
    };
    type Make<'a> = &'a dyn Fn(&mut Module, V, V) -> (Ty, Op);
    let cases: [(Make, Result<(), &str>); 32] = [
        (&|m, _, n| (m.int(32), Op::Bin(Bin::Shl, n, n)), Ok(())),
        (&|m, _, n| (m.int(32), Op::Bin(Bin::Add, n, half(m).1)), Err(TWO_TYPES)),
        (&|m, _, _| { let (t, x) = half(m); (t, Op::Bin(Bin::SDiv, x, x)) }, Ok(())),
        (&|m, _, _| { let (t, x) = half(m); (t, Op::Bin(Bin::UDiv, x, x)) }, Err(NOT_ITS_TYPE)),
        (&|m, _, _| { let (t, x) = half(m); (t, Op::Bin(Bin::Xor, x, x)) }, Err(NOT_ITS_TYPE)),
        (&|m, _, n| (m.float(), Op::Bin(Bin::Add, n, n)), Err(NOT_ITS_RESULT)),
        (&|m, _, n| (m.float(), Op::Cast(Cast::Bitcast, n)), Ok(())),
        (&|m, _, n| (m.half(), Op::Cast(Cast::Bitcast, n)), Err(NO_CONVERSION)),
        (&|m, _, n| (m.int(32), Op::Cast(Cast::Trunc, n)), Err(NO_CONVERSION)),
        (&|m, _, n| (m.int(16), Op::Cast(Cast::ZExt, n)), Err(NO_CONVERSION)),
        (&|m, _, n| (m.int(32), Op::Cast(Cast::FpToUi, n)), Err(NO_CONVERSION)),
        (&|m, _, _| { let x = half(m).1; (m.half(), Op::Cast(Cast::FpExt, x)) }, Err(NO_CONVERSION)),
        (&|m, _, _| { let x = half(m).1; (m.int(1), Op::Cmp(Pred::Eq, x, x)) }, Err(NOT_ITS_TYPE)),
        (&|m, _, n| (m.int(1), Op::Cmp(Pred::Olt, n, n)), Err(NOT_ITS_TYPE)),
        (&|m, yes, n| (m.int(1), Op::Cmp(Pred::Ne, yes, n)), Err(TWO_TYPES)),
        (&|m, _, n| (m.int(32), Op::Cmp(Pred::Ne, n, n)), Err(NOT_ITS_RESULT)),
        (&|m, yes, n| (m.int(32), Op::Select(yes, n, n)), Ok(())),
        (&|m, _, n| (m.int(32), Op::Select(n, n, n)), Err(NO_CONDITION)),
        (&|m, yes, n| (m.int(32), Op::Select(yes, n, half(m).1)), Err(TWO_TYPES)),
        (&|m, _, n| (m.int(32), Op::Extract(n, 0)), Err(NO_FIELD)),
        (&|m, _, _| { let (t, x) = record(m); (t, Op::Extract(x, 1)) }, Ok(())),
        (&|m, _, _| { let (t, x) = record(m); (t, Op::Extract(x, 2)) }, Err(NO_FIELD)),
        (&|m, _, _| { let x = record(m).1; (m.int(1), Op::Extract(x, 1)) }, Err(NOT_ITS_RESULT)),
        (&|m, _, n| called(m, &[n]), Ok(())),
        (&|m, yes, _| called(m, &[yes]), Err(OTHER_CALL)),
        (&|m, _, n| called(m, &[n, n]), Err(OTHER_CALL)),
        (&|m, _, n| { let to = words(m); (m.void(), Op::Store(to, n)) }, Ok(())),
        (&|m, yes, _| { let to = words(m); (m.void(), Op::Store(to, yes)) }, Err(OTHER_MEMORY)),
        (&|m, _, _| { let from = words(m); (m.float(), Op::Load(from)) }, Err(OTHER_MEMORY)),
        (&|m, _, n| { let to = words(m); (m.int(32), Op::AtomicRmw(Rmw::Add, to, n)) }, Ok(())),
        (&|m, yes, _| { let to = words(m); (m.int(1), Op::AtomicRmw(Rmw::Add, to, yes)) }, Err(OTHER_MEMORY)),
        (&|m, _, _| { let t = m.float(); let x = m.int_const(t, 1); (t, Op::Bin(Bin::Add, x, x)) }, Err(OTHER_CONSTANT)),
    ];
    for (n, (make, wanted)) in cases.into_iter().enumerate() {
        assert_eq!(fault(make), wanted, "case {n}");
    }
}

/// A record of two words nobody filled, and the type of a word.
fn record(m: &mut Module) -> (Ty, V) {
    let i32 = m.int(32);
    let pair = m.named_struct("pair", vec![i32; 2]);
    (i32, m.undef(pair))
}

/// A word of group memory.
fn words(m: &mut Module) -> V {
    let i32 = m.int(32);
    m.global("word", i32, 3)
}

/// A call of a function from a word to a word.
fn called(m: &mut Module, args: &[V]) -> (Ty, Op) {
    let i32 = m.int(32);
    let V::Func(f) = m.function("f", i32, &[i32], None) else { unreachable!() };
    let start = m.args.len() as u32;
    m.args.extend_from_slice(args);
    (i32, Op::Call(f, crate::write::dxil::format::module::Range { start, len: args.len() as u32 }))
}

#[test]
fn a_join_and_a_branch_take_values_of_their_type() {
    assert_eq!(diamond(|n, _, first, arm| vec![(n, first), (n, arm)], false), Ok(()));
    let (mut m, yes, n, i32) = start();
    let (first, next) = (m.current(), m.new_block());
    m.end(Term::Br(next));
    m.begin(next);
    let phi = m.phi(i32);
    m.set_phi(phi, &[(yes, first)]);
    m.end(Term::Ret);
    assert_eq!(m.verify().unwrap_err().what, OTHER_JOIN);
    let (mut m, ..) = start();
    let next = m.new_block();
    m.end(Term::CondBr(n, next, next));
    m.begin(next);
    m.end(Term::Ret);
    assert_eq!(m.verify().unwrap_err().what, NO_CONDITION);
}
