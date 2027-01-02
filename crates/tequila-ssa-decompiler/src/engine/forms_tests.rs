//! The programs are those the drawing tests have (`tests/common/stages.rs`).

#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "../../tests/common/stages.rs"]
mod stages;

use super::*;
use crate::clean::{Semantic, check, text};
use stages::{SMOOTH, named, pixel, target, vector};

fn made(p: &Clean, form: Form, early: bool) -> Result<Clean, &'static str> {
    let mut p = p.clone();
    make(&mut p, &form, early)?;
    assert_eq!(check::check(&p), Ok(()), "{}", text::print(&p));
    Ok(p)
}

fn of_pixel(p: &Clean, form: PixelForm) -> Result<Clean, &'static str> {
    made(p, Form::Pixel(form), true)
}

/// Reads parts 0 and 1 of a value of four, nothing of the next, one of the last.
fn reads_some() -> Clean {
    let four = Ty::of(Scalar::F32, 4);
    let inputs = vec![named("A", 0, four, SMOOTH, 0, 0), named("A", 1, four, SMOOTH, 1, 0), named("B", 3, Ty::F32, SMOOTH, 2, 1)];
    pixel(inputs, vec![target(0, four)], |b| {
        let [x, y, z] = [(0, 0), (0, 1), (2, 0)].map(|(n, k)| stages::part(b, n, k));
        let colour = vector(b, [x, y, z, x]);
        b.write(Op::Output(0), &[colour]);
    })
}

fn list(l: &[Parameter]) -> Vec<(String, u32, u8, u8)> {
    let name = |a: &Parameter| if let Semantic::Named(n) = &a.semantic { n.clone() } else { format!("{:?}", a.semantic) };
    l.iter().map(|a| (name(a), a.index, a.ty.width, a.place.map_or(99, |at| at.row))).collect()
}

#[test]
fn the_plain_form_changes_nothing_and_another_stage_has_none() {
    let p = stages::killed();
    assert_eq!(made(&p, Form::Plain, true).unwrap(), p);
    assert_eq!(made(&p, Form::Mesh(MeshForm::default()), true), Err("a form of another stage"));
    assert_eq!(made(&stages::mesh(), Form::Pixel(PixelForm::default()), true), Err("a form of another stage"));
}

#[test]
fn a_forced_order_holds_where_the_program_has_an_early_one() {
    let form = Form::Pixel(PixelForm { forced_order: true, ..Default::default() });
    let killed = stages::killed();
    assert_eq!(made(&killed, form, true).unwrap().stage, Stage::Pixel { early_depth: true });
    assert_eq!(made(&killed, form, false).unwrap().stage, Stage::Pixel { early_depth: false });
    let writes = stages::depth(Semantic::Depth);
    assert!(made(&writes, form, true).is_err_and(|why| why.contains("depth, stencil or coverage")));
    assert!(made(&writes, form, false).is_ok());
}

#[test]
fn a_quad_mask_kills_first_and_brings_its_position() {
    let mask = |position_row, keeps_early| PixelForm { quad_mask: Some(QuadMask { position_row, keeps_early }), ..Default::default() };
    let p = of_pixel(&reads_some(), mask(None, false)).unwrap();
    assert_eq!(list(&p.interface.inputs)[3], ("Position".into(), 0, 4, 3));
    let Some(Stmt::If { then, .. }) = p.body(p.main).iter().find(|s| matches!(s, Stmt::If { .. })) else { panic!() };
    assert_eq!(p.body(*then), [Stmt::Kill]);
    assert_eq!(p.resources.last().unwrap().bound, Bound::Root { slot: QUAD_MASK_SLOT });
    // The row of the stage in front, unless something is there.
    assert_eq!(list(&of_pixel(&reads_some(), mask(Some(7), false)).unwrap().interface.inputs)[3].3, 7);
    assert_eq!(of_pixel(&reads_some(), mask(Some(2), false)), Err("a quad mask whose position row holds an input"));
    // Early only where the pipeline writes no depth.
    let mut early = reads_some();
    early.stage = Stage::Pixel { early_depth: true };
    for keeps in [false, true] {
        assert_eq!(of_pixel(&early, mask(None, keeps)).unwrap().stage, Stage::Pixel { early_depth: keeps });
    }
}

#[test]
fn a_linked_pixel_has_only_what_it_reads() {
    let p = of_pixel(&reads_some(), PixelForm { linked: true, ..Default::default() }).unwrap();
    assert_eq!(list(&p.interface.inputs), [("A".into(), 0, 2, 0), ("B".into(), 3, 1, 2)]);
}

/// An input signature: name, number, parts, those read.
fn signature(list: &[(&str, u32, u8, u8)]) -> Vec<u8> {
    let mut part = Vec::new();
    let mut names = Vec::new();
    part.extend([list.len() as u32, 8].map(u32::to_le_bytes).concat());
    for (name, index, parts, read) in list {
        let at = 8 + 32 * list.len() + names.len();
        part.extend([0, at as u32, *index, 0, 3, 0].map(u32::to_le_bytes).concat());
        part.extend([*parts, *read, 0, 0, 0, 0, 0, 0]);
        names.extend(name.bytes().chain([0]));
    }
    part.extend(names);
    let mut file = b"DXBC".to_vec();
    file.resize(28, 0);
    file.extend([1, 36].map(u32::to_le_bytes).concat());
    file.extend(b"ISG1");
    file.extend((part.len() as u32).to_le_bytes());
    file.extend(part);
    file
}

#[test]
fn a_linked_mesh_makes_only_what_is_read() {
    // `SCREEN` stands at the second column of its row in the pixel's list.
    let read = signature(&[("texcoord", 0, 0b11, 0b01), ("SCREEN", 0, 0b10, 0b10), ("ID", 0, 1, 0), ("OTHER", 0, 1, 1)]);
    let linked = |behind| made(&stages::mesh(), Form::Mesh(MeshForm { linked: Some(behind), limited: false }), false);
    let p = linked(Behind::Pixel(&read)).unwrap();
    assert_eq!(list(&p.interface.outputs), [("Position".into(), 0, 4, 0), ("TEXCOORD".into(), 0, 1, 1), ("SCREEN".into(), 0, 1, 2)]);
    assert_eq!(list(&p.interface.primitives), [("PrimitiveId".into(), 0, 1, 0)]);
    let none = linked(Behind::Nobody).unwrap();
    assert_eq!(list(&none.interface.outputs), [("Position".into(), 0, 4, 0)]);
    assert!(linked(Behind::Pixel(b"DXBC")).is_err());
    assert!(linked(Behind::Pixel(b"nothing")).is_err());
}

/// The counts stand between the two arms of one question, and nothing of the
/// program outside them.
#[test]
fn a_group_past_the_limit_does_nothing() {
    let p = made(&stages::mesh(), Form::Mesh(MeshForm { limited: true, linked: None }), false).unwrap();
    let main = p.body(p.main);
    let arms: Vec<_> = main.iter().filter_map(|s| if let Stmt::If { when, .. } = s { Some(*when) } else { None }).collect();
    assert!(arms.len() == 2 && arms[0] == arms[1]);
    let Op::Compare(Compare::UnsignedLt) = p.def(arms[0]).op else { panic!() };
    let [group, groups, ..] = p.def(arms[0]).args;
    assert_eq!(p.def(group).op, Op::Input(Input::GroupId(0)));
    let Op::Access(a) = p.def(groups).op else { panic!() };
    let on = p.access(a).on.unwrap().resource;
    assert_eq!(p.resources[on.0 as usize].bound, Bound::Root { slot: GROUP_LIMIT_SLOT });
    let accesses = |lines: &[Stmt]| lines.iter().filter(|s| matches!(s, Stmt::Let(v) if matches!(p.def(*v).op, Op::Access(_)))).count();
    assert_eq!(accesses(main), 1);
    let says = main.iter().position(|s| matches!(s, Stmt::Do(v) if p.def(*v).op == Op::MeshCounts)).unwrap();
    let Stmt::Do(says_at) = main[says] else { panic!() };
    assert!(p.def(says_at).args[..2].iter().all(|&n| matches!(p.def(n).op, Op::Join(_))));
    assert!(matches!(main[says + 1..], [Stmt::If { .. }]));
}
