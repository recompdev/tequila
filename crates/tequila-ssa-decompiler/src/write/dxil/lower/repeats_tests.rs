use super::*;
use crate::build::{Build, entry, whole};
use crate::clean::{Compare, Input, Sampling, check, text};
use crate::run::{Memory, run as compute};

const HEAD: &str = "
program { stage: Compute { threads: [1, 1, 1] }, wave: 64 }
r0 = { class: Read, shape: Structured { stride: 32 }, element: None, channels: 0, bound: Table { slot: 0, dword: 0, count: 1 } }
r1 = { class: Write, shape: Bytes, element: None, channels: 0, bound: Table { slot: 0, dword: 1, count: 1 } }
r2 = { class: Read, shape: Bytes, element: None, channels: 0, bound: Root { slot: 2 } }
%0 = Input(GroupId(0)) : u32
%90 = Input(GroupId(1)) : u32
";

/// Which way the branches go.
const WAY: &str = "{ %91 = Compare(IntEq) %90 1u : bool\n";

/// The words of each load left, in the order of the bodies. The program writes
/// the same as before, whichever way its branch goes.
fn left(body: &str) -> Vec<u8> {
    let before = text::parse(&format!("{HEAD}{}", body.replacen('{', WAY, 1))).unwrap();
    check::check(&before).unwrap();
    let mut after = before.clone();
    run(&mut after);
    crate::dead::dead(&mut after);
    check::check(&after).unwrap();
    assert!(!run(&mut after.clone()), "nothing is left to do");
    for way in [0, 1] {
        let mut a = Memory { buffers: vec![(1..65).collect(), (100..164).collect(), (200..264).collect()], ..Memory::default() };
        let mut b = a.clone();
        compute(&before, [1, way, 0], &mut a).unwrap();
        compute(&after, [1, way, 0], &mut b).unwrap();
        assert_eq!(a, b, "{}", text::print(&after));
    }
    let mut loads = Vec::new();
    each_line(&after, after.main, &mut |s| {
        if let Stmt::Let(v) = s
            && let Op::Access(id) = after.def(v).op
            && let What::Load { .. } = after.access(id).what
        {
            loads.push(after.ty(v).width);
        }
    });
    loads
}

/// Field `byte` of the record this group has.
fn field(n: u32, byte: u32, ty: &str) -> String {
    format!("%{n} = Access({{ on: {{ resource: r0 }}, at: Element {{ index: %0, byte: {byte} }}, what: Load {{ mask: 1 }} }}) : {ty}\n")
}

fn word(n: u32, of: &str, byte: u32) -> String {
    format!("%{n} = Access({{ on: {{ resource: {of} }}, at: Bytes({byte}), what: Load {{ mask: 1 }} }}) : u32\n")
}

fn keep(n: u32, at: u32) -> String {
    format!("do Access({{ on: {{ resource: r1 }}, at: Bytes({at}), what: Store {{ mask: 1, data: %{n} }} }}) : u32\n")
}

#[test]
fn a_read_is_not_made_again_under_a_branch_or_behind_it() {
    let (a, b, c) = (field(1, 4, "u32"), field(2, 4, "u32"), field(3, 4, "u32"));
    let body = format!("{{ {a} {} if %91 {{ {b} {} }} {c} {} }}", keep(1, 0), keep(2, 4), keep(3, 8));
    assert_eq!(left(&body), [1]);
}

#[test]
fn a_read_in_one_arm_is_not_there_for_the_other_nor_behind_them() {
    let (a, b, c) = (field(1, 4, "u32"), field(2, 4, "u32"), field(3, 4, "u32"));
    let body = format!("{{ if %91 {{ {a} {} }} else {{ {b} {} }} {c} {} }}", keep(1, 0), keep(2, 4), keep(3, 8));
    assert_eq!(left(&body), [1, 1, 1]);
}

#[test]
fn the_first_load_takes_what_later_ones_read_of_the_record() {
    let (a, b, c) = (field(1, 4, "u32"), field(2, 12, "u32"), field(3, 0, "u32"));
    let body = format!("{{ {a} {} if %91 {{ {b} {} }} {c} {} }}", keep(1, 0), keep(2, 4), keep(3, 8));
    assert_eq!(left(&body), [4]);
    // Five words are two loads.
    let (b, c) = (field(2, 16, "u32"), field(3, 20, "u32"));
    let body = format!("{{ {a} {} if %91 {{ {b} {} }} {c} {} }}", keep(1, 0), keep(2, 4), keep(3, 8));
    assert_eq!(left(&body), [4, 1]);
}

/// Under a branch the field may be of another type; in the same body such
/// fields stay two loads.
#[test]
fn a_field_of_another_type_comes_along_from_another_body() {
    let (a, b) = (field(1, 4, "u32"), field(2, 8, "f32"));
    let bits = "%3 = Bits %2 : u32\n";
    assert_eq!(left(&format!("{{ {a} {} if %91 {{ {b} {bits} {} }} }}", keep(1, 0), keep(3, 4))), [2]);
    assert_eq!(left(&format!("{{ {a} {b} {bits} {} {} }}", keep(1, 0), keep(3, 4))), [1, 1]);
}

#[test]
fn a_part_a_long_way_behind_is_a_load_of_its_own() {
    let sum = |i: u32| format!("%{} = IntAdd %{} 1u : u32\n", 101 + i, if i == 0 { 0 } else { 100 + i });
    let body = |n: u32| {
        let between: String = (0..n).map(sum).collect();
        let out = format!("{} {} {}", keep(1, 0), keep(2, 4), keep(100 + n, 8));
        format!("{{ {} {between} {} {out} }}", field(1, 4, "u32"), field(2, 8, "u32"))
    };
    assert_eq!(left(&body(FAR - 1)), [2]);
    assert_eq!(left(&body(FAR)), [1, 1]);
}

/// The driver makes one load of three in a row whatever their types; one that
/// has the middle word already would leave it a second.
#[test]
fn a_word_of_another_type_in_between_keeps_two_loads_apart() {
    let (a, b, c) = (field(1, 0, "u32"), field(2, 4, "f32"), field(4, 8, "u32"));
    let out = format!("%3 = Bits %2 : u32\n {} {}", keep(1, 0), keep(4, 8));
    assert_eq!(left(&format!("{{ {a} {b} {c} {out} {} }}", keep(3, 4))), [1, 1, 1]);
    assert_eq!(left(&format!("{{ {a} {c} {} {} }}", keep(1, 0), keep(4, 8))), [3]);
}

/// Loads for the whole wave grow for another body alone, and only where the
/// program is short.
#[test]
fn a_load_for_the_wave_grows_for_another_body_in_a_short_program() {
    let (a, b) = (field(1, 4, "u32 uniform"), field(2, 8, "u32 uniform"));
    assert_eq!(left(&format!("{{ {a} {b} {} {} }}", keep(1, 0), keep(2, 4))), [1, 1]);
    let body = |n: usize| {
        let sum = |i: usize| format!("%{} = IntAdd %{} 1u : u32\n", 101 + i, if i == 0 { 0 } else { 100 + i });
        let rest: String = (0..n).map(sum).collect();
        format!("{{ {a} {} if %91 {{ {b} {} }} {rest} {} }}", keep(1, 0), keep(2, 4), keep(100 + n as u32, 8))
    };
    assert_eq!(left(&body(1)), [2]);
    assert_eq!(left(&body(SMALL)), [1, 1]);
}

/// The differences are those of the lanes that run: another body, or a lane
/// gone since, and it is another sample.
#[test]
fn a_sample_by_the_quad_is_made_again_where_other_lanes_run() {
    let again = |f: fn(&mut Build, &dyn Fn(&mut Build), Value), level: Level| {
        let mut b = Build::new([64, 1, 1]);
        let texture = b.resource(Class::Read, Shape::Texture2D { array: false, samples: false }, entry(0));
        let sampler = b.resource(Class::Sampler, Shape::Sampler { compares: false }, entry(1));
        let (way, x) = (b.u32(1), b.f32(0.5));
        let how = Sampling { sampler: whole(sampler), level, against: None, offset: [None; 3], least: None };
        let sample = |b: &mut Build| {
            let at = Address::Texel([Some(x), Some(x), None, None]);
            let v = b.access(Some(whole(texture)), at, What::Sample { mask: 1, how }, Ty::F32);
            b.line(Stmt::Let(v));
        };
        let group = b.input(Input::GroupId(0), Ty::U32);
        let when = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[group, way]);
        f(&mut b, &sample, when);
        let p = b.finish();
        let mut w = Walk::new(&p);
        w.body(p.main);
        w.first.iter().flatten().count()
    };
    let twice = |b: &mut Build, sample: &dyn Fn(&mut Build), _: Value| (0..2).for_each(|_| sample(b));
    let under = |b: &mut Build, sample: &dyn Fn(&mut Build), when: Value| {
        sample(b);
        b.choose(when, |b| sample(b), |_| {});
    };
    let gone = |b: &mut Build, sample: &dyn Fn(&mut Build), when: Value| {
        sample(b);
        b.choose(when, |b| b.line(Stmt::Kill), |_| {});
        sample(b);
    };
    assert_eq!([again(twice, Level::Implicit), again(under, Level::Implicit), again(gone, Level::Implicit)], [1, 0, 0]);
    assert_eq!([again(under, Level::Zero), again(gone, Level::Zero)], [1, 1]);
}

/// Its words past the end are nobody's: the load may not take one that the way
/// it stands on does not read.
#[test]
fn a_buffer_given_by_its_address_is_not_read_wider() {
    let out = format!("{} {}", keep(1, 0), keep(9, 4));
    let body = |b: u32| format!("{{ {} if %91 {{ {} {} }} {} {out} }}", word(1, "r2", 4), word(2, "r2", b), keep(2, 8), word(9, "r2", 4));
    assert_eq!(left(&body(8)), [1, 1]);
    assert_eq!(left(&body(4)), [1]);
}

#[test]
fn a_view_that_is_written_is_read_again_behind_a_write_and_in_a_loop() {
    let out = format!("{} {}", keep(1, 40), keep(2, 44));
    let (a, b) = (word(1, "r1", 0), word(2, "r1", 0));
    assert_eq!(left(&format!("{{ {a} {b} {out} }}")), [1]);
    assert_eq!(left(&format!("{{ {a} {} {b} {out} }}", keep(1, 0))), [1, 1]);
    assert_eq!(left(&format!("{{ {a} if %91 {{ {} }} {b} {out} }}", keep(0, 0))), [1, 1]);
    assert_eq!(left(&format!("{{ {a} loop L0 {{ {b} {out} break L0 }} }}")), [1, 1]);
}

/// A store promises a view for reading nothing until the program waits.
#[test]
fn a_view_for_reading_is_read_again_behind_a_barrier_alone() {
    let out = format!("{} {}", keep(1, 40), keep(2, 44));
    let (a, b) = (field(1, 4, "u32"), field(2, 4, "u32"));
    assert_eq!(left(&format!("{{ {a} {} {b} {out} }}", keep(1, 0))), [1]);
    assert_eq!(left(&format!("{{ {a} do DeviceBarrier : u32\n {b} {out} }}")), [1, 1]);
    assert_eq!(left(&format!("{{ {a} loop L0 {{ {b} {out} do DeviceBarrier : u32\n break L0 }} }}")), [1, 1]);
}

/// The place is computed twice, and read from a join that was set in between.
#[test]
fn a_place_is_known_by_what_it_is_computed_from() {
    let at = |n: u32, of: &str| format!("%{n} = IntAdd {of} 1u : u32\n");
    let load = |n: u32, at: u32| {
        format!("%{n} = Access({{ on: {{ resource: r0 }}, at: Element {{ index: %{at}, byte: 0 }}, what: Load {{ mask: 1 }} }}) : u32\n")
    };
    let out = format!("{} {}", keep(1, 40), keep(2, 44));
    assert_eq!(left(&format!("{{ {}{}{}{}{out} }}", at(5, "%0"), load(1, 5), at(6, "%0"), load(2, 6))), [1]);
    assert_eq!(left(&format!("{{ {}{}{}{}{out} }}", at(5, "%0"), load(1, 5), at(6, "%90"), load(2, 6))), [1, 1]);
}

/// Taken for the same in all lanes, the view of one would be read for all.
#[test]
fn a_load_for_several_keeps_a_view_that_may_differ() {
    let head = HEAD.replace("bound: Root { slot: 2 }", "bound: Heap");
    let load = |n: u32, byte: u32| {
        format!("%{n} = Access({{ on: {{ resource: r2, index: %90, per_lane: true }}, at: Bytes({byte}), what: Load {{ mask: 1 }} }}) : u32\n")
    };
    let body = format!("{head}{WAY} {} {} if %91 {{ {} {} }} }}", load(1, 4), keep(1, 0), load(2, 8), keep(2, 4));
    let mut p = text::parse(&body).unwrap();
    check::check(&p).unwrap();
    run(&mut p);
    crate::dead::dead(&mut p);
    let mut loads = Vec::new();
    each_line(&p, p.main, &mut |s| {
        if let Stmt::Let(v) = s
            && let Op::Access(id) = p.def(v).op
        {
            loads.push((p.ty(v).width, p.access(id).on.unwrap().per_lane));
        }
    });
    assert_eq!(loads, [(2, true)]);
}
