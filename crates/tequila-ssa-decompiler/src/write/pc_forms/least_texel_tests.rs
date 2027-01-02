use super::super::gathers;
use crate::clean::check::check;
use crate::clean::{Bound, Clean, Filter, Fold, Op, Sampler, Stmt, What, each_line};
use crate::culling::{But, SAMPLER, program};

/// Gathers, loads and samples of the picture.
fn reads(p: &Clean) -> [usize; 3] {
    let mut all = [0; 3];
    each_line(p, p.main, &mut |s| {
        let Stmt::Let(v) = s else { return };
        let Op::Access(a) = p.def(v).op else { return };
        let a = p.access(a);
        if a.on.is_some_and(|on| on.resource.0 == 0) {
            match a.what {
                What::Gather { .. } => all[0] += 1,
                What::Load { .. } => all[1] += 1,
                What::Sample { .. } => all[2] += 1,
                _ => {}
            }
        }
    });
    all
}

fn after(but: But) -> Clean {
    let mut p = program(but);
    check(&p).unwrap();
    assert!(gathers::run(&mut p));
    check(&p).unwrap();
    p
}

#[test]
fn a_gather_for_its_least_texel_is_one_sample() {
    let asked = gathers::least_samplers(&program(But::Nothing));
    let p = after(But::Nothing);
    assert_eq!(reads(&p), [0, 0, 4]);
    // One sampler for the program, the title's own but for how it filters.
    let least = Sampler { mip: Filter::Point, fold: Fold::Minimum, ..SAMPLER };
    assert_eq!(p.resources.iter().filter(|r| r.bound == Bound::Fixed(least)).count(), 1);
    assert_eq!(asked, [least]);
    // The level's size is made once for the four, in front of their arms.
    let sizes = |lines: &[Stmt]| lines.iter().filter(|s| matches!(s, Stmt::Let(v) if p.def(*v).op == Op::Reciprocal)).count();
    assert_eq!(sizes(p.body(p.main)), 2);
    assert_eq!(p.bodies.iter().map(|b| sizes(b)).sum::<usize>(), 2);
}

#[test]
fn a_gather_for_anything_else_is_its_four_texels() {
    let all = [But::AlsoStored, But::Greatest, But::OtherQuestion, But::OtherInstead, But::FirstLeftOut, But::Moved, But::HalfLevel, But::Whole];
    for but in all {
        assert_eq!(reads(&after(but)), [0, 16, 0], "{but:?}");
    }
}
