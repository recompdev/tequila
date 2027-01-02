use super::*;
use crate::clean::{check, text};

const HEAD: &str = "
program { stage: Compute { threads: [8, 1, 1] }, wave: 32 }
r0 = { class: Constants, shape: Bytes, element: None, channels: 0, bound: Root { slot: 0 } }
r1 = { class: Write, shape: Bytes, element: None, channels: 0, bound: Root { slot: 1 } }
r2 = { class: Read, shape: Bytes, element: None, channels: 0, bound: Heap }
%0 = Input(GroupIndex) : u32
%1 = Input(RootConstant { slot: 3, word: 0 }) : u32 uniform
";

/// How many masks are left, and the program.
fn left(body: &str) -> (usize, String) {
    let mut p = text::parse(&format!("{HEAD}{body}")).unwrap();
    check::check(&p).unwrap();
    let changed = marks(&mut p);
    check::check(&p).unwrap();
    assert!(!marks(&mut p.clone()), "once is enough");
    let mut masks = 0;
    each_line(&p, p.main, &mut |s| masks += usize::from(matches!(s, Stmt::Let(v) if p.def(v).op == Op::And)));
    let text = text::print(&p);
    assert_eq!(changed, text != text::print(&text::parse(&format!("{HEAD}{body}")).unwrap()));
    (masks, text)
}

/// Two arms that each read the descriptor `number`.
fn arms(number: &str, first: &str, second: &str) -> String {
    let arm = |n: u32, mask: &str| {
        format!(
            "%{n}0 = And {number} {mask} : u32 uniform
             %{n}1 = Access({{ on: {{ resource: r2, index: %{n}0 }}, at: Bytes(0), what: Load {{ mask: 1 }} }}) : u32
             do Access({{ on: {{ resource: r1 }}, at: Bytes(0), what: Store {{ mask: 1, data: %{n}1 }} }}) : u32"
        )
    };
    format!(
        "{{
         %2 = Access({{ on: {{ resource: r0 }}, at: Bytes(16), what: Load {{ mask: 1 }} }}) : u32 uniform
         %3 = Compare(IntEq) %0 1u : bool
         if %3 {{ {} }} else {{ {} }}
         }}",
        arm(1, first),
        arm(2, second)
    )
}

const VIEW: &str = "134217727u";

#[test]
fn the_marks_of_one_number_are_taken_off_once() {
    // Behind the line that makes it, and of an input before the first line.
    for number in ["%2", "%1"] {
        let (masks, text) = left(&arms(number, VIEW, VIEW));
        assert_eq!(masks, 1, "{text}");
        assert!(text.find("And").unwrap() < text.find("if ").unwrap(), "{text}");
    }
}

#[test]
fn other_masks_stay_where_they_are() {
    // Of views and of pairs of them, and the author's own of 16 bits.
    for (first, second) in [(VIEW, "67108863u"), ("65535u", "65535u"), (VIEW, "134217726u")] {
        let (masks, text) = left(&arms("%2", first, second));
        assert_eq!(masks, 2, "{text}");
        assert!(text.find("And").unwrap() > text.find("if ").unwrap(), "{text}");
    }
}

/// The access of a line that is gone is still in the list.
#[test]
fn a_line_that_is_gone_counts_for_nothing() {
    let mut p = text::parse(&format!("{HEAD}{}", arms("%2", VIEW, VIEW))).unwrap();
    let arm = p.bodies.iter().position(|b| b.iter().any(|s| matches!(s, Stmt::Let(v) if p.def(*v).op == Op::And))).unwrap();
    p.bodies[arm].clear();
    let before = text::print(&p);
    assert!(!marks(&mut p));
    assert_eq!(text::print(&p), before);
}
