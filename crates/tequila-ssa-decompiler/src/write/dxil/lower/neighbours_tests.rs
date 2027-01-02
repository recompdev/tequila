use super::*;
use crate::clean::{check, text};
use crate::run::{Memory, run as compute};
use crate::write::dxil::tests::OPTIONS;

const HEAD: &str = "
program { stage: Compute { threads: [1, 1, 1] }, wave: 64 }
r0 = { class: Read, shape: Structured { stride: 32 }, element: None, channels: 0, bound: Root { slot: 0 } }
r1 = { class: Write, shape: Bytes, element: None, channels: 0, bound: Root { slot: 1 } }
%0 = Input(GroupId(0)) : u32
";

/// The program with its loads joined, which leaves the same memory; and how
/// many components each load has.
fn joined(body: &str) -> Vec<u8> {
    let before = text::parse(&format!("{HEAD}{body}")).unwrap();
    check::check(&before).unwrap();
    let mut after = before.clone();
    run(&mut after, &OPTIONS);
    check::check(&after).unwrap();
    assert!(!run(&mut after.clone(), &OPTIONS), "nothing is left to join");
    let mut a = Memory { buffers: vec![(1..65).collect(), (100..164).collect()], ..Memory::default() };
    let mut b = a.clone();
    compute(&before, [2, 1, 1], &mut a).unwrap();
    compute(&after, [2, 1, 1], &mut b).unwrap();
    assert_eq!(a, b, "{}", text::print(&after));
    let mut loads = Vec::new();
    crate::clean::each_line(&after, after.main, &mut |s| {
        if let Stmt::Let(v) = s
            && let Op::Access(id) = after.def(v).op
            && let What::Load { .. } = after.access(id).what
        {
            loads.push(after.ty(v).width);
        }
    });
    loads
}

fn field(n: u32, byte: u32) -> String {
    format!("%{n} = Access({{ on: {{ resource: r0 }}, at: Element {{ index: %0, byte: {byte} }}, what: Load {{ mask: 1 }} }}) : u32\n")
}

fn keep(n: u32, at: u32) -> String {
    format!("do Access({{ on: {{ resource: r1 }}, at: Bytes({at}), what: Store {{ mask: 1, data: %{n} }} }}) : u32\n")
}

#[test]
fn fields_side_by_side_are_one_load() {
    let all: String = [12, 0, 4, 8, 16, 28, 4].iter().zip(1..).map(|(&byte, n)| field(n, byte)).collect();
    let kept: String = (1..8).map(|n| keep(n, 4 * n)).collect();
    // The first four and the one read twice; the fifth; the last field.
    assert_eq!(joined(&format!("{{ {all} {kept} }}")), [4, 1, 1]);
}

#[test]
fn a_load_of_two_joins_as_a_vector() {
    let two = "%1 = Access({ on: { resource: r0 }, at: Element { index: %0, byte: 8 }, what: Load { mask: 3 } }) : u32x2
        do Access({ on: { resource: r1 }, at: Bytes(0), what: Store { mask: 3, data: %1 } }) : u32\n";
    // The store stands in the way of the load behind it, not of the one before.
    assert_eq!(joined(&format!("{{ {} {two} {} {} {} }}", field(2, 4), field(3, 0), keep(2, 8), keep(3, 12))), [3, 1]);
}

#[test]
fn no_load_passes_a_write_or_a_barrier() {
    let own = |n: u32, byte: u32| {
        format!("%{n} = Access({{ on: {{ resource: r1 }}, at: Bytes({byte}), what: Load {{ mask: 1 }} }}) : u32\n")
    };
    let out = format!("{}{}", keep(1, 40), keep(2, 44));
    assert_eq!(joined(&format!("{{ {}{}{out} }}", own(1, 0), own(2, 4))), [2]);
    assert_eq!(joined(&format!("{{ {}{}{}{out} }}", own(1, 0), keep(1, 4), own(2, 4))), [1, 1]);
    assert_eq!(joined(&format!("{{ {}do DeviceBarrier : u32\n{}{out} }}", own(1, 0), own(2, 4))), [1, 1]);
    assert_eq!(joined(&format!("{{ {}if true {{ {} }}{}{out} }}", own(1, 0), keep(1, 4), own(2, 4))), [1, 1]);
}

#[test]
fn an_address_worked_out_again_is_the_same_address() {
    let part = |n: u32, by: &str, byte: u32| {
        format!(
            "%{n} = {by} : u32
            %{} = Access({{ on: {{ resource: r0 }}, at: Element {{ index: %0, byte: at %{n} + {byte} }}, what: Load {{ mask: 1 }} }}) : u32\n",
            n + 1
        )
    };
    let kept: String = [2, 4, 6, 8].iter().map(|&n| keep(n, 4 * n)).collect();
    let of = |last: &str| {
        let parts = [("ShiftLeft %0 2u", 0), ("ShiftLeft %0 2u", 4), ("ShiftLeft %0 2u", 12), (last, 8)];
        parts.iter().zip([1, 3, 5, 7]).map(|((by, byte), n)| part(n, by, *byte)).collect::<String>()
    };
    assert_eq!(joined(&format!("{{ {} {kept} }}", of("ShiftLeft %0 2u"))), [4]);
    // Another sum is another address.
    assert_eq!(joined(&format!("{{ {} {kept} }}", of("ShiftLeft %0 3u"))), [2, 1, 1]);
}

#[test]
fn fields_of_several_types_are_one_load() {
    let float = |n: u32, byte: u32, width: &str, mask: u32| {
        format!("%{n} = Access({{ on: {{ resource: r0 }}, at: Element {{ index: %0, byte: {byte} }}, what: Load {{ mask: {mask} }} }}) : f32{width}\n")
    };
    let out = |n: u32, at: u32, mask: u32| {
        format!("do Access({{ on: {{ resource: r1 }}, at: Bytes({at}), what: Store {{ mask: {mask}, data: %{n} }} }}) : u32\n")
    };
    let row = format!("{}{}{}", field(1, 0), float(2, 4, "", 1), field(3, 8));
    assert_eq!(joined(&format!("{{ {row}{}{}{} }}", keep(1, 0), out(2, 4, 1), keep(3, 8))), [3]);
    // One of several components, and the same word in two types.
    let row = format!("{}{}{}", float(1, 4, "x2", 3), field(2, 0), field(3, 8));
    assert_eq!(joined(&format!("{{ {row}{}{}{} }}", out(1, 0, 3), keep(2, 8), keep(3, 12))), [3]);
    // The word between them is read by nobody.
    let row = format!("{}{}", field(1, 0), float(2, 8, "", 1));
    assert_eq!(joined(&format!("{{ {row}{}{} }}", keep(1, 0), out(2, 4, 1))), [1, 1]);
}

#[test]
fn what_the_wave_loads_keeps_its_type() {
    let row = |uniform: &str| {
        let load = |n: u32, byte: u32, ty: &str| {
            format!("%{n} = Access({{ on: {{ resource: r0 }}, at: Element {{ index: %0, byte: {byte} }}, what: Load {{ mask: 1 }} }}) : {ty}{uniform}\n")
        };
        let kept = "do Access({ on: { resource: r1 }, at: Bytes(4), what: Store { mask: 1, data: %2 } }) : u32\n";
        joined(&format!("{{ {}{}{}{kept} }}", load(1, 0, "u32"), load(2, 4, "f32"), keep(1, 0)))
    };
    assert_eq!(row(""), [2]);
    assert_eq!(row(" uniform"), [1, 1]);
}
