use super::*;
use crate::engine::rt_gather::entry::tests::{general, Fake, E, S};
use crate::engine::rt_gather::tail::tests::three;

const LEVELS: u64 = 0xD_C000;

/// What the pass keeps, and how many strands it gives away.
fn pass(m: &crate::engine::rt_gather::mem::Sparse, e: &Entry, t: f32) -> (Parts, usize) {
    let mut calls = Vec::new();
    let kept = parts(m, &World::test(), S, e, t, &mut calls);
    (kept, calls.len())
}

#[test]
fn without_the_scenes_switch_every_strand_goes_on_as_a_strand() {
    let (m, t) = (three(), Fake::default());
    let (p, given) = pass(&m, &general(&m, &t), 0.0);
    assert_eq!((p.set, given), ([0b111, 0, 0, 0, 0, 0, 0, 0], 0));
    assert_eq!(p.distance2, 300.0 * 300.0, "the last strand's distance stays in the entity's place");
}

#[test]
fn an_entity_without_a_live_list_of_its_own_is_left() {
    let t = Fake::default();
    for (at, v) in [(E + 0x2A8, 0u8), (E + 0x33D, 0)] {
        let mut m = three();
        m.put_u8(at, v);
        assert_eq!(pass(&m, &general(&m, &t), 0.0).0.set, [0; 8]);
    }
    let mut m = three();
    m.put_u64(E + 0x298, 0);
    assert_eq!(pass(&m, &general(&m, &t), 0.0).0.set, [0; 8]);
    let mut m = three();
    m.put_u32(E + 0x228, 0);
    assert_eq!(pass(&m, &general(&m, &t), 0.0).0.set, [0; 8]);
}

/// Three strands within the margin, of which the second is posed.
fn gates(bit: u32) -> crate::engine::rt_gather::mem::Sparse {
    const POSES: u64 = 0xD_D000;
    let mut m = three();
    m.put_u8(S + 0x313, 1).put_f32(S + 0x318, 1000.0).put_u8(E + 0x33D, 0x14).put_u32(E + 0x360, bit);
    m.put_u64(E + 0x310, POSES).put_u32(E + 0x338, 77).put_u32(POSES, 77).put_u32(POSES + 4, 5).put_u32(POSES + 8, 77);
    m
}

#[test]
fn an_open_gate_is_posed_whatever_the_strand_added_last_says() {
    let t = Fake::default();
    let asked = |m: &_, w: &World, e: Entry| {
        let mut calls = Vec::new();
        let kept = parts(m, w, S, &e, 0.0, &mut calls);
        (kept.set[0], calls.iter().map(|c| c.index).collect::<Vec<_>>())
    };
    let plain = |m: &_| Entry { always: false, handle_flag: 0, flags_12a: 0, ..general(m, &t) };
    let w = World::test();
    for bit in [0, 0x8000_0000] {
        let m = gates(bit);
        assert_eq!(asked(&m, &w, plain(&m)), (0b101, vec![1]), "{bit:#x}: only the posed one");
        assert_eq!(asked(&m, &w, Entry { flags_12a: 0x10, ..plain(&m) }), (0, vec![0, 1, 2]), "{bit:#x}: the entity's own flag still opens all");
    }
    // The engine's way: all by the one bit. So too for a strand alone, for strands without poses, and where all are posed or none is.
    let engine = World { own_poses: false, ..World::test() };
    for (bit, all) in [(0, (0, vec![0, 1, 2])), (0x8000_0000, (0b111, vec![]))] {
        let mut m = gates(bit);
        assert_eq!(asked(&m, &engine, plain(&m)), all);
        m.put_u8(E + 0x33D, 0x10);
        assert_eq!(asked(&m, &w, plain(&m)), all);
        let mut m = gates(bit);
        m.put_u64(E + 0x310, 0);
        assert_eq!(asked(&m, &w, plain(&m)), all);
        for alike in [5, 77] {
            let mut m = gates(bit);
            (0..3).for_each(|i| drop(m.put_u32(0xD_D000 + 4 * i, alike)));
            assert_eq!(asked(&m, &w, plain(&m)), all, "{alike}");
        }
        let mut m = gates(bit);
        m.put_u32(E + 0x228, 1);
        assert_eq!(asked(&m, &w, plain(&m)), if bit == 0 { (0, vec![0]) } else { (1, vec![]) });
    }
}

#[test]
fn a_strand_with_a_level_or_within_the_margin_is_given_to_the_simple_models() {
    // Sizes are 8; the strands are 100, 200 and 300 away.
    let (mut m, t) = (three(), Fake::default());
    m.put_u8(S + 0x313, 1).put_f32(S + 0x318, 150.0);
    let e = Entry { always: false, handle_flag: 0, flags_12a: 0, ..general(&m, &t) };
    let (p, given) = pass(&m, &e, 0.0);
    assert_eq!((p.set[0], given), (0b110, 1), "158 reaches the first only");

    m.put_u64(E + 0x350, LEVELS).put_u8(LEVELS, 0xFF).put_u8(LEVELS + 1, 2).put_u8(LEVELS + 2, 0xFF);
    let (p, given) = pass(&m, &e, 0.0);
    assert_eq!((p.set[0], given), (0b100, 2), "a level of its own needs no distance");

    // Too thin for the reach: neither given nor kept.
    let (p, given) = pass(&m, &e, 64.0 / (150.0 * 150.0));
    assert_eq!((p.set[0], given), (0b100, 1));

    // A closed entity without a handle gives nothing.
    m.put_u32(E + 0x360, 0x8000_0000);
    let (p, given) = pass(&m, &e, 0.0);
    assert_eq!((p.set[0], given), (0b111, 0));
    let (p, given) = pass(&m, &Entry { flags_12a: 0x10, ..e }, 0.0);
    assert_eq!((p.set[0], given), (0b100, 2), "bit 4 of the entity's flags opens it");

    // "Always" asks no distance; all given leaves nothing for the walk.
    m.put_u32(E + 0x360, 0);
    let (p, given) = pass(&m, &Entry { always: true, ..e }, 0.0);
    assert_eq!((p.set, given), ([0; 8], 3), "the entity is left, the strands given are still counted");

    // What is handed over: the strand's own level, else the entity's.
    let mut calls = Vec::new();
    m.put_u32(E + 0x360, 0);
    parts(&m, &World::test(), S, &Entry { handle_flag: 1, level: 3, ..e }, 0.0, &mut calls);
    let first = PartCall { record: e.record, index: 0, level: 3, a6: 1, a7: 0 };
    assert_eq!(calls, [first, PartCall { index: 1, level: 2, ..first }], "the first is within the margin, the second has a level");
    calls.clear();
    parts(&m, &World::test(), S, &Entry { always: true, flags_12a: 0x10, level: 3, ..e }, 0.0, &mut calls);
    assert_eq!(calls.iter().map(|c| (c.index, c.level, c.a7)).collect::<Vec<_>>(), [(0, 3, 1), (1, 2, 1), (2, 3, 1)]);
}
