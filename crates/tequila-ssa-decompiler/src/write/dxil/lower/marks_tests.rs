use super::*;
use crate::clean::{check, text};
use crate::write::dxil::tests::OPTIONS;

/// Whether the view `index` is said to differ between lanes, on a driver that
/// keeps masks and on one that does not.
fn said(shape: &str, index: &str) -> [bool; 2] {
    let body = format!(
        "
program {{ stage: Compute {{ threads: [8, 1, 1] }}, wave: 32 }}
r0 = {{ class: Read, {shape}, bound: Heap }}
r1 = {{ class: Write, shape: Bytes, element: None, channels: 0, bound: Root {{ slot: 1 }} }}
%0 = Input(RootConstant {{ slot: 3, word: 0 }}) : u32 uniform
{{
%1 = And %0 134217727u : u32 uniform
%2 = And %0 67108863u : u32 uniform
%3 = ShiftLeft %2 1u : u32 uniform
%4 = And %0 65535u : u32 uniform
%5 = Access({{ on: {{ resource: r0, index: {index} }}, at: Whole, what: Size {{ mask: 1 }} }}) : u32 uniform
do Access({{ on: {{ resource: r1 }}, at: Bytes(0), what: Store {{ mask: 1, data: %5 }} }}) : u32
}}"
    );
    [true, false].map(|masks_same_number| {
        let mut p = text::parse(&body).unwrap();
        check::check(&p).unwrap();
        let changed = run(&mut p, &Options { masks_same_number, ..OPTIONS });
        check::check(&p).unwrap();
        assert_eq!(changed, p.accesses[0].on.unwrap().per_lane);
        changed
    })
}

const TEXTURE: &str = "shape: Texture2D { array: false, samples: false }, element: Float, channels: 4";

#[test]
fn a_masked_number_of_a_texture_may_differ() {
    assert_eq!(said(TEXTURE, "%1"), [true, false]);
    assert_eq!(said(TEXTURE, "%3"), [true, false]);
}

/// A number without the mask gains nothing, and the driver reads a buffer that
/// may differ for each lane alone.
#[test]
fn others_are_said_as_they_are() {
    for index in ["%0", "%2", "%4"] {
        assert_eq!(said(TEXTURE, index), [false; 2], "{index}");
    }
    assert_eq!(said("shape: Bytes, element: None, channels: 0", "%1"), [false; 2]);
}
