// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::super::Driver;
use super::*;
use crate::savings::Savings;
use crate::clean::{Border, Element, Filter, Fold, Sampler, Test, Wrap};

/// A book that gives one slot to all.
struct Slot1030;

impl Samplers for Slot1030 {
    fn slot(&self, _: &Sampler, _: bool) -> Result<u32, &'static str> {
        Ok(1030)
    }
}

const AMD: Card = Card { driver: Driver::Amd, lanes: (32, 64), fused_by_name: true, last_view: None, points_cut: false, savings: Savings::ALL };

fn layout(card: Card) -> Layout<'static> {
    Layout { card, samplers: &Slot1030, own: RefCell::default() }
}

fn resource(class: Class, shape: Shape, bound: Bound) -> Resource {
    Resource { class, shape, element: Element::Float, channels: 4, bound, layout: Vec::new(), register: None, ordered: false }
}

fn table(dword: u32) -> Bound {
    Bound::Table { slot: 3, dword, count: Some(1) }
}

fn slot(card: Card, r: &Resource) -> Slot {
    match layout(card).place(r, true).unwrap() {
        Place::Slot(s) => s,
        other => panic!("{other:?}"),
    }
}

const WORDS: StartWords = StartWords { words: Register { space: 1, index: 255 }, shift: 26, mask: 15 };

#[test]
fn root_parameters_keep_their_number() {
    let on = layout(AMD);
    assert_eq!(on.root_constants(7), Register { space: 2, index: 7 });
    let root = resource(Class::Read, Shape::Bytes, Bound::Root { slot: 9 });
    assert_eq!(on.place(&root, false), Ok(Place::Register(Register { space: 1, index: 9 })));
}

#[test]
fn a_constant_view_of_a_table_has_a_register_where_nobody_chooses() {
    let on = layout(AMD);
    let at = |dword| resource(Class::Constants, Shape::Bytes, table(dword));
    assert_eq!(on.place(&at(40), false), Ok(Place::Register(Register { space: 0x103, index: 5 })));
    assert!(matches!(on.place(&at(40), true), Ok(Place::Slot(Slot { entry: 5, .. }))));
    // Behind the last entry that has one.
    assert!(matches!(on.place(&at(8 * 0x1_0000), false), Ok(Place::Slot(_))));
    assert!(on.place(&at(41), false).is_err());
}

/// Its register beside its slot, where the register says all of it.
#[test]
fn a_view_of_a_table_has_a_register_where_nobody_chooses() {
    let register = |card, r: &Resource, chosen| match layout(card).place(r, chosen).unwrap() {
        Place::Entry { register, slot } => {
            assert_eq!(Place::Slot(slot), layout(card).place(r, true).unwrap());
            Some(register)
        }
        Place::Slot(_) => None,
        other => panic!("{other:?}"),
    };
    let picture = resource(Class::Read, Shape::Texture2D { array: false, samples: false }, table(40));
    let of = |class, shape| resource(class, shape, table(40));
    let elements = |stride| of(Class::Read, Shape::Structured { stride });
    for r in [&picture, &of(Class::Write, Shape::Bytes), &elements(16), &elements(12)] {
        assert_eq!(register(AMD, r, false), Some(Register { space: 0x103, index: 5 }));
        assert_eq!(register(AMD, r, true), None);
        // Such a table may end behind its heap, and a register is not held.
        assert_eq!(register(Card { last_view: Some(999_999), ..AMD }, r, false), None);
        // Mesa finds it with less by its slot.
        assert_eq!(register(Card { driver: Driver::Radv, ..AMD }, r, false), None);
        assert!(register(Card { driver: Driver::Other, ..AMD }, r, false).is_some());
    }
    // Two whose slot is asked what it holds, and two that ask for more.
    let turns = Resource { ordered: true, ..of(Class::Write, Shape::Bytes) };
    let long = Resource { element: Element::Long, class: Class::Write, ..picture.clone() };
    for r in [&elements(0), &of(Class::Read, Shape::Scene), &turns, &long] {
        assert_eq!(register(AMD, r, false), None);
    }
    let far = resource(Class::Read, Shape::Bytes, table(8 * 0x1_0000));
    assert_eq!(register(AMD, &far, false), None);
}

#[test]
fn a_table_is_the_byte_of_its_first_descriptor() {
    let view = slot(AMD, &resource(Class::Read, Shape::Bytes, table(16)));
    assert_eq!(view.table, Some(Table { word: Register { space: 3, index: 3 }, shift: 5, whole: true }));
    assert_eq!((view.entry, view.last), (2, u32::MAX));
    let sampler = slot(AMD, &resource(Class::Sampler, Shape::Sampler { compares: false }, table(16)));
    assert_eq!(sampler.table, Some(Table { word: Register { space: 3, index: 3 }, shift: 4, whole: true }));
    assert_eq!((sampler.entry, sampler.last), (4, 2047));
}

/// The rest in front of a view is looked for where the host may leave one, and
/// then a slot the program chooses is held inside the buffer of the words.
#[test]
fn only_a_view_that_may_step_off_16_reads_its_word() {
    let of = |stride, bound| resource(Class::Read, Shape::Structured { stride }, bound);
    for stride in [0, 4, 12, 24, 116] {
        let s = slot(AMD, &of(stride, table(8)));
        assert_eq!((s.start, s.last), (Some(WORDS), (1 << 21) - 1));
        assert_eq!(slot(AMD, &of(stride, Bound::Heap)).start, None);
        assert_eq!(slot(Card { driver: Driver::Radv, ..AMD }, &of(stride, table(8))).start, None);
    }
    for stride in [16, 32, 48] {
        assert_eq!(slot(AMD, &of(stride, table(8))).start, None);
    }
    assert_eq!(slot(AMD, &resource(Class::Write, Shape::Bytes, table(8))).start, None);
}

/// A trace through a slot of another kind may hang the card.
#[test]
fn a_scene_is_known_by_the_word_of_its_slot() {
    for bound in [Bound::Heap, table(8)] {
        let s = slot(AMD, &resource(Class::Read, Shape::Scene, bound));
        assert_eq!((s.scene, s.last), (Some(SceneWord { words: WORDS.words, word: 0xC000_0000 }), (1 << 21) - 1));
    }
    assert_eq!(slot(AMD, &resource(Class::Read, Shape::Bytes, Bound::Heap)).scene, None);
}

#[test]
fn an_element_without_a_size_has_that_of_its_descriptor() {
    let of = |stride, bound| slot(AMD, &resource(Class::Read, Shape::Structured { stride }, bound));
    for bound in [Bound::Heap, table(8)] {
        let s = of(0, bound.clone());
        assert_eq!((s.element, s.last), (Some(StartWords { shift: 0, mask: 0x3FF_FFFF, ..WORDS }), (1 << 21) - 1));
        assert_eq!(of(12, bound).element, None);
    }
}

/// The console's atomics are the same on texels and on elements of one word.
#[test]
fn a_written_buffer_of_words_says_whether_it_is_of_texels() {
    let of = |class, stride, bound| slot(AMD, &resource(class, Shape::Structured { stride }, bound));
    let s = of(Class::Write, 4, table(8));
    assert_eq!((s.texels, s.last), (Some(StartWords { shift: 31, mask: 1, ..WORDS }), (1 << 21) - 1));
    assert_eq!(slot(Card { driver: Driver::Radv, ..AMD }, &resource(Class::Write, Shape::Structured { stride: 4 }, table(8))).texels, s.texels);
    for other in [of(Class::Read, 4, table(8)), of(Class::Write, 8, table(8)), of(Class::Write, 4, Bound::Heap)] {
        assert_eq!(other.texels, None);
    }
}

/// What a hit asks for: two views of the heap by their number alone.
#[test]
fn the_points_of_a_hit_are_named_behind_the_view_words() {
    let points = layout(AMD).hit_points().unwrap();
    assert_eq!((points.words, points.deformed, points.strands), (WORDS.words, 6_291_456, 6_291_457));
    for shape in [Shape::Bytes, Shape::Texels] {
        let s = slot(AMD, &resource(Class::Read, shape, Bound::Heap));
        assert_eq!((s.table, s.entry, s.start), (None, 0, None));
    }
}

#[test]
fn a_smaller_heap_holds_every_view() {
    let small = Card { last_view: Some(999_999), ..AMD };
    let of = |stride| resource(Class::Read, Shape::Structured { stride }, table(8));
    assert_eq!((slot(small, &of(16)).last, slot(small, &of(12)).last), (999_999, 999_999));
    // The title's tables may end behind it: each view by itself.
    assert_eq!([small, AMD].map(|card| slot(card, &of(12)).table.unwrap().whole), [false, true]);
}

#[test]
fn a_sampler_of_the_program_is_where_the_host_books_it_and_is_named_once() {
    let one = Sampler {
        min: Filter::Linear,
        mag: Filter::Linear,
        mip: Filter::Linear,
        anisotropy: 1,
        wrap: [Wrap::Clamp; 3],
        least_lod: 0,
        most_lod: 0xFFF,
        lod_bias: 0,
        fold: Fold::Average,
        test: Test::Less,
        border: Border::OpaqueBlack,
        rounds: false,
    };
    let of = |compares| resource(Class::Sampler, Shape::Sampler { compares }, Bound::Fixed(one));
    let on = layout(AMD);
    let place = Place::Slot(Slot { table: None, entry: 1030, last: 1030, start: None, scene: None, element: None, texels: None });
    for compares in [false, true, false] {
        assert_eq!(on.place(&of(compares), false), Ok(place));
    }
    let asked: Vec<bool> = on.own.borrow().iter().map(|s| s.compares).collect();
    assert_eq!(asked, [false, true]);
}
