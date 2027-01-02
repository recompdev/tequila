use super::*;
use crate::build::Build;
use crate::clean::{Kind, check};
use crate::compute::compute;

/// Bits where rules of whole numbers go wrong, and a float of every class.
pub(crate) const BITS: [u32; 24] = [
    0, 0x8000_0000, 1, 0x8000_0001, 0x007F_FFFF, 0x0080_0000, 0x3F80_0000, 0xBF80_0000, 0x3F80_0001, 0x4049_0FDB,
    0x7F7F_FFFF, 0xFF7F_FFFF, 0x7F80_0000, 0xFF80_0000, 0x7FC0_1234, 0xFFC0_1234, 0x7F80_1234, 2, 31, 32, 33, 255,
    0x7FFF_FFFF, 0xFFFF_FFFF,
];
const SHORTS: [u32; 12] = [0, 1, 2, 15, 16, 17, 255, 0x7FFF, 0x8000, 0x8001, 0xFFF0, 0xFFFF];
/// Numbers a program computes with.
const FLOATS: [f32; 15] =
    [0.0, 1.0, -1.0, 0.5, -0.5, 0.25, 2.0, -3.0, 0.3, -0.7, 1.5, 7.25, 100.0, 1e-3, -40.0];
const HALVES: [u32; 9] = [0, 0x3C00, 0xBC00, 0x3800, 0x3555, 0xC200, 0x4B40, 0x1419, 0x4000];

fn picks(s: Scalar) -> Vec<u32> {
    match s {
        Scalar::Bool => vec![0, 1],
        Scalar::F32 => FLOATS.map(f32::to_bits).to_vec(),
        Scalar::F16 => HALVES.to_vec(),
        Scalar::U32 | Scalar::I32 => BITS.to_vec(),
        Scalar::U16 | Scalar::I16 => SHORTS.to_vec(),
    }
}

/// Whether a float came near enough: the last digits, or the last of the
/// largest number it was made of.
pub(crate) fn near(a: f32, b: f32) -> bool {
    a == b || a.is_nan() && b.is_nan() || (a - b).abs() <= 2e-6 * a.abs().max(b.abs()).max(16.0)
}

/// One type of a kind, for a rule about operands of so many bits.
fn some(kind: Kind, bits: u32, result: Scalar, first: Scalar) -> Scalar {
    let all = [Scalar::F32, Scalar::F16, Scalar::U32, Scalar::U16, Scalar::Bool];
    let sized = |s: &Scalar| s.bits() == bits || !matches!(kind, Kind::Int | Kind::Float | Kind::Any);
    all.into_iter().filter(sized).find(|&s| kind.takes(s, result, first)).unwrap()
}

/// The types of the operands of a pattern.
fn types(term: &Term, whole: Scalar, bits: u32, out: &mut [Scalar; 4]) {
    let Term::Op(op, scalar, args) = *term else { return };
    let result = scalar.unwrap_or(whole);
    let mut first = result;
    for (n, (t, &kind)) in args.iter().zip(op.info().takes).enumerate() {
        let s = some(kind, bits, result, first);
        if n == 0 {
            first = s;
        }
        match t {
            Term::Any(n) => out[usize::from(*n)] = s,
            _ => types(t, s, bits, out),
        }
    }
}

/// A side of a rule on numbers, with its type.
pub(crate) fn side(term: &Term, whole: Scalar, operands: &[(Scalar, u32)]) -> (Scalar, u32) {
    match *term {
        Term::Any(n) => operands[usize::from(n)],
        Term::Bits(scalar, bits) => (scalar, bits),
        Term::Op(op, scalar, args) => {
            let to = scalar.unwrap_or(whole);
            let args: Vec<(Scalar, u32)> = args.iter().map(|t| side(t, whole, operands)).collect();
            let of = args[0].0;
            let args: Vec<u32> = args.iter().map(|a| a.1).collect();
            (to, compute(op, of, to, &args).unwrap_or_else(|| panic!("{op:?} has no line in `compute`")))
        }
    }
}

fn operands(term: &Term) -> usize {
    match *term {
        Term::Any(n) => usize::from(n) + 1,
        Term::Bits(..) => 0,
        Term::Op(_, _, args) => args.iter().map(operands).max().unwrap_or(0),
    }
}

/// Both sides of every rule agree on every choice of operands its condition
/// allows, whole numbers to the bit and floats nearly; and the program the
/// rule leaves keeps the rules of the form.
pub(crate) fn holds(table: &[Rule]) {
    for rule in table {
        let Term::Op(op, scalar, _) = rule.from else { panic!("{} is about no operation", rule.name) };
        let whole = scalar.unwrap_or_else(|| {
            let size = if op.info().takes[0] == Kind::Result || op.info().takes[0] == Kind::Wide { rule.bits } else { 32 };
            some(op.info().gives, size, Scalar::F32, Scalar::F32)
        });
        let mut of = [Scalar::U32; 4];
        types(&rule.from, whole, rule.bits, &mut of);
        let count = operands(&rule.from);
        let lists: Vec<Vec<u32>> = of[..count].iter().map(|&s| picks(s)).collect();
        // The condition is asked of constants.
        let mut constants = Build::new([1; 3]);
        let mut asked = 0;
        for n in 0..lists.iter().map(Vec::len).product() {
            let mut rest = n;
            let picked: Vec<(Scalar, u32)> = lists
                .iter()
                .zip(of)
                .map(|(list, s)| {
                    let bits = list[rest % list.len()];
                    rest /= list.len();
                    (s, bits)
                })
                .collect();
            if let Some(when) = rule.when {
                constants.p.values.clear();
                let mut v = [Value::NONE; 4];
                for (v, &(s, bits)) in v.iter_mut().zip(&picked) {
                    *v = constants.constant(s, bits);
                }
                if !when(&constants.p, &v) {
                    continue;
                }
            }
            asked += 1;
            let (from, to) = (side(&rule.from, whole, &picked), side(&rule.to, whole, &picked));
            assert_eq!(from.0, to.0, "{}", rule.name);
            let same = match whole {
                Scalar::F32 => near(f32::from_bits(from.1), f32::from_bits(to.1)),
                _ => from.1 == to.1,
            };
            assert!(same, "{}: {picked:x?} gives {:x}, the result {:x}", rule.name, from.1, to.1);
        }
        assert!(asked > 0, "{}: no operands fit", rule.name);
        leaves_a_program(rule, whole, &of[..count]);
    }
}

fn leaves_a_program(rule: &Rule, whole: Scalar, of: &[Scalar]) {
    let mut b = Build::new([1; 3]);
    let mut operands = [Value::NONE; 4];
    for (v, &s) in operands.iter_mut().zip(of) {
        let x = b.constant(s, 1);
        *v = b.make(Op::Select, Ty::one(s), &[x, x, x]);
        let yes = b.constant(Scalar::Bool, 1);
        b.p.values[v.0 as usize].args[0] = yes;
    }
    let mut p = b;
    let zero = p.constant(whole, 0);
    let yes = p.constant(Scalar::Bool, 1);
    let line = p.make(Op::Select, Ty::one(whole), &[yes, zero, zero]);
    let mut p = p.finish();
    each_line(&mut p, |e, s| {
        *s == Stmt::Let(line) && {
            put(e, &rule.to, line, &operands);
            true
        }
    });
    check::check(&p).unwrap_or_else(|broken| panic!("{}: {broken}", rule.name));
}

#[test]
fn a_false_rule_is_found() {
    let table = [Rule::new("a sum is no difference", op(Op::IntSub, &[A, B]), op(Op::IntAdd, &[A, B]))];
    assert!(std::panic::catch_unwind(|| holds(&table)).is_err());
}
