use super::*;
use crate::clean::{check, text};
use crate::run::{Memory, run as compute};
use crate::write::dxil::tests::OPTIONS;

const HEAD: &str = "
program { stage: Compute { threads: [70, 1, 1] }, wave: 32 }
r0 = { class: Write, shape: Bytes, element: None, channels: 0, bound: Root { slot: 0 } }
r1 = { class: Write, shape: Structured { stride: 8 }, element: None, channels: 0, bound: Root { slot: 1 } }
%0 = Input(GroupIndex) : u32
";

/// Who the lane is, and what the wave gives together.
const START: &str = "{
%1 = LaneIndex : u32
%2 = FirstLane %1 : u32 uniform
%3 = Reduce(IntAdd) %0 : u32 uniform
%4 = Compare(IntEq) %2 %1 : bool
%5 = Compare(IntEq) %0 %1 : bool
%6 = IsFirstLane : bool
%7 = And %0 4u : u32
%8 = And %3 4u : u32 uniform
";

/// How many atomics of the body the driver is kept from. What they leave is as
/// before.
fn kept(body: &str) -> usize {
    let before = text::parse(&format!("{HEAD}{}", body.replacen('{', START, 1))).unwrap();
    check::check(&before).unwrap();
    let mut after = before.clone();
    let options = Options { gathers_atomics: true, ..OPTIONS };
    let changed = run(&mut after, &options);
    check::check(&after).unwrap();
    assert!(!run(&mut after.clone(), &options), "nothing is left to do");
    assert!(!run(&mut before.clone(), &Options { gathers_atomics: false, ..OPTIONS }), "other drivers are left alone");
    let mut a = Memory { buffers: vec![vec![5; 64]; 2], ..Memory::default() };
    let mut b = a.clone();
    compute(&before, [1; 3], &mut a).unwrap();
    compute(&after, [1; 3], &mut b).unwrap();
    assert_eq!(a, b, "{}", text::print(&after));
    assert_ne!(a.buffers, vec![vec![5; 64]; 2], "the atomics run");
    let kept = after.values.iter().filter(|d| d.op == Op::IntSub).count();
    assert_eq!(kept != 0, changed);
    kept
}

fn atomic(at: &str, op: &str) -> String {
    let r = usize::from(at.starts_with("Element"));
    format!("do Access({{ on: {{ resource: r{r} }}, at: {at}, what: Atomic {{ op: {op}, data: %3 }} }}) : u32\n")
}

#[test]
fn what_one_lane_does_is_not_gathered_again() {
    for at in ["Bytes(8)", "Bytes(at %8 + 12)", "Element { index: 3u, byte: 4 }"] {
        for op in ["Add", "Or", "UnsignedMax"] {
            let one = atomic(at, op);
            assert_eq!(kept(&format!("{{ if %4 {{ {one} }} }}")), 1, "{at} {op}");
            assert_eq!(kept(&format!("{{ if %6 {{ {one} }} }}")), 1, "{at} {op}");
            // All that is under the question is of that lane.
            assert_eq!(kept(&format!("{{ if %4 {{ if %5 {{ {one} }} else {{ {one} }} }} }}")), 2, "{at} {op}");
        }
    }
}

#[test]
fn what_more_lanes_do_is_left_to_the_driver() {
    let one = atomic("Bytes(8)", "Add");
    assert_eq!(kept(&format!("{{ {one} }}")), 0);
    assert_eq!(kept(&format!("{{ if %5 {{ {one} }} }}")), 0, "a number that is not the first lane's");
    assert_eq!(kept(&format!("{{ if %4 {{ }} else {{ {one} }} }}")), 0, "all but the first");
    assert_eq!(kept(&format!("{{ if %4 {{ {one} }} {one} }}")), 1, "behind the question all run again");
}

#[test]
fn what_the_driver_does_not_gather_stays() {
    // An address of each lane, and an atomic whose parts make no whole.
    let own = "do Access({ on: { resource: r0 }, at: Bytes(at %7), what: Atomic { op: Add, data: %3 } }) : u32";
    assert_eq!(kept(&format!("{{ if %4 {{ {own} }} }}")), 0);
    assert_eq!(kept(&format!("{{ if %4 {{ {} }} }}", atomic("Bytes(8)", "Swap"))), 0);
}
