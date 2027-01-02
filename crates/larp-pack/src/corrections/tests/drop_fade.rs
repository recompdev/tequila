// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The fade of the drops of rain: the title's, and none where the constant is 1.

use super::super::drop_fade;
use super::*;

/// Fades four values of a texel, two by each constant.
fn drops(step: f32) -> Clean {
    let mut b = Build::new([1; 3]);
    let constants = buffer(&mut b, Class::Constants);
    let kept = buffer(&mut b, Class::Write);
    let step = b.f32(step);
    for n in 0..4 {
        let by = b.load(constants, bytes(None, n / 2 * 4), Ty::F32);
        let there = b.load(kept, bytes(None, n * 4), Ty::F32);
        let times = b.make(Op::FloatMulZero, Ty::F32, &[by, there]);
        let less = b.make(Op::FloatAdd, Ty::F32, &[there, step]);
        // The console's compiler orders the operands as it likes.
        let both = if n % 2 == 0 { [times, less] } else { [less, times] };
        let v = b.make(Op::FloatMin, Ty::F32, &both);
        b.store(kept, bytes(None, n * 4), v);
    }
    improved(b)
}

#[test]
fn a_drop_stays_as_it_is_where_the_constant_is_one() {
    let after = |p: &Clean, by: [f32; 2], there: [f32; 4]| {
        let mut memory = Memory { buffers: vec![by.map(f32::to_bits).to_vec(), there.map(f32::to_bits).to_vec()], ..Default::default() };
        run(p, [1; 3], &mut memory).unwrap();
        memory.buffers.remove(1)
    };
    let title = drops(-1.0 / 255.0);
    let mut p = title.clone();
    assert!(drop_fade::repair(&mut p));
    check::check(&p).unwrap();
    for there in (0..=255u8).map(|n| [f32::from(n) / 255.0; 4]) {
        // The title's two constants: every bit as before.
        assert_eq!(after(&p, [0.8, 0.97], there), after(&title, [0.8, 0.97], there));
        assert_eq!(after(&p, [1.0; 2], there), there.map(f32::to_bits));
        // Each texture looks at its own.
        let one = after(&p, [1.0, 0.97], there);
        assert_eq!((&one[..2], &one[2..]), (&there.map(f32::to_bits)[..2], &after(&title, [0.8, 0.97], there)[2..]));
    }
    assert!(!drop_fade::repair(&mut p), "it is changed once");
    assert!(!drop_fade::repair(&mut drops(-1.0 / 256.0)));
}
