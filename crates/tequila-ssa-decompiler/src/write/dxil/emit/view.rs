// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! From a resource to a handle, through what the host answered.

use super::Emit;
use super::entry::BindingClass;
use super::ops::{Ops, Props, Written};
use super::textures::{Texel, has_texels};
use crate::clean::{self, Access, Binding, Class, Def, ResourceId, Shape, Value, What};
use crate::write::dxil::format::{Bin, Pred, V};
use crate::write::dxil::{Place, Refused, Register, Slot, StartWords, Table, no_rule};

/// The bytes of a constant view whose size only the host knows: D3D12's most.
const CONSTANT_VIEW: u32 = 0x1_0000;

/// A buffer of texels among DXIL's kinds of resources, and its whole numbers of
/// 32 bits among the types of components.
const TEXEL_BUFFER: u32 = 10;
const UNSIGNED: u32 = 5;

/// What divides the address of a view of the root signature, and that of every
/// view: the bytes of a word.
const ROOT_VIEW_ON: u32 = 4;

/// A view a line can use.
#[derive(Debug, Clone, Copy)]
pub(super) struct View {
    pub handle: V,
    /// The bytes in front of the console's first one.
    pub start: Option<V>,
    /// The console's first byte is at an address this divides.
    pub on: u32,
    /// Whether the slot holds a scene, where the program computes the slot of
    /// one.
    pub scene: Option<V>,
    /// The bytes of an element, where only the descriptor says them.
    pub element: Option<V>,
    /// Where only the descriptor says whether the words are texels: the yes or
    /// no, and the view as one of texels, which has no bytes in front.
    pub texels: Option<(V, V)>,
}

/// A register some line reads.
#[derive(Debug, Clone, Copy)]
pub(super) struct Bound {
    pub class: BindingClass,
    pub register: Register,
    /// Of a constant buffer: the size, one number for the handle, the metadata
    /// and the pipeline data.
    pub bytes: u32,
    /// What the handle is made for.
    pub props: Props,
    handle: V,
}

/// A table whose entries are held together, by its first slot.
struct HeldTable {
    word: Register,
    /// The furthest entry read at a place the program knows.
    furthest: u32,
    /// The least [`Slot::last`] of them.
    last: u32,
    start: Option<V>,
}

pub(super) struct Views<'a> {
    places: &'a [Option<Place>],
    /// The registers handles were made of.
    pub bound: Vec<Bound>,
    /// Whether a view was taken from the heap, and a sampler from its own.
    pub from_heap: bool,
    pub samplers: bool,
    /// Whether a written texture is read as more than one component.
    pub typed_loads: bool,
    /// Whether an atomic is on a texel of 64 bits.
    pub long_atomics: bool,
    /// Resources some access of which is coherent: one handle serves all
    /// accesses, so it says it for all.
    pub coherent: Vec<bool>,
    /// What the texels of each resource are.
    pub texels: &'a [Texel],
    /// Resources with atomics and no other access, which would tell a buffer of
    /// texels from one of elements.
    atomics_alone: Vec<bool>,
    /// The first word of each table read.
    table_words: Vec<(Register, V)>,
    tables: Vec<HeldTable>,
    /// The views made so far that this line can see, by resource, index and
    /// what they are made for.
    made: Vec<(ResourceId, Option<Value>, Props, View)>,
}

impl<'a> Views<'a> {
    pub fn new(places: &'a [Option<Place>], texels: &'a [Texel]) -> Self {
        Views {
            places,
            bound: Vec::new(),
            from_heap: false,
            samplers: false,
            typed_loads: false,
            long_atomics: false,
            coherent: vec![false; places.len()],
            texels,
            atomics_alone: vec![false; places.len()],
            table_words: Vec::new(),
            tables: Vec::new(),
            made: Vec::new(),
        }
    }

    /// What is made from here to [`Self::close`] is seen only between them.
    pub fn open(&self) -> usize {
        self.made.len()
    }

    pub fn close(&mut self, scope: usize) {
        self.made.truncate(scope);
    }

    /// The handle of a register, made once, in the first block.
    fn bind(&mut self, o: &mut Ops, class: BindingClass, register: Register, bytes: u32, props: Props) -> V {
        if let Some(b) = self.bound.iter().find(|b| b.class == class && b.register == register) {
            return b.handle;
        }
        let handle = o.bound_handle(class.number(), register, props);
        self.bound.push(Bound { class, register, bytes, props, handle });
        handle
    }

    /// The handle of a register for `props`; `None` where it has another type.
    fn typed(&mut self, o: &mut Ops, class: BindingClass, register: Register, props: Props) -> Option<V> {
        let other = |b: &Bound| b.class == class && b.register == register && b.props != props;
        (!self.bound.iter().any(other)).then(|| self.bind(o, class, register, 0, props))
    }

    /// A constant buffer of `count` words.
    pub fn words(&mut self, o: &mut Ops, register: Register, count: u32) -> V {
        self.bind(o, BindingClass::Constants, register, 4 * count, Props::constants(4 * count))
    }

    /// Takes in an entry that is read at a known place of its table.
    fn hold_table(&mut self, slot: Slot) {
        let Some(table) = slot.table.filter(|t| t.whole) else { return };
        let i = self.tables.iter().position(|t| t.word == table.word).unwrap_or_else(|| {
            self.tables.push(HeldTable { word: table.word, furthest: 0, last: u32::MAX, start: None });
            self.tables.len() - 1
        });
        let t = &mut self.tables[i];
        (t.furthest, t.last) = (t.furthest.max(slot.entry), t.last.min(slot.last));
    }

    /// The first slot of a table, and whether it is held for all its entries.
    /// One minimum for the table, and the driver takes the entry into the load.
    fn table_start(&mut self, o: &mut Ops, table: Table, known: bool) -> (V, bool) {
        let word = self.table_word(o, table.word);
        let shift = o.m.i32(table.shift);
        let held = self.tables.iter().position(|t| known && t.word == table.word && t.last != u32::MAX && t.furthest <= t.last);
        let Some(i) = held else { return (o.m.bin(Bin::LShr, word, shift), false) };
        if let Some(start) = self.tables[i].start {
            return (start, true);
        }
        let start = o.m.bin(Bin::LShr, word, shift);
        let last = o.m.i32(self.tables[i].last - self.tables[i].furthest);
        let start = o.binary(40, start, last);
        self.tables[i].start = Some(start);
        (start, true)
    }

    fn table_word(&mut self, o: &mut Ops, register: Register) -> V {
        if let Some(&(_, word)) = self.table_words.iter().find(|w| w.0 == register) {
            return word;
        }
        let h = self.words(o, register, 1);
        let first = o.m.i32(0);
        let row = o.constant_row(h, first, false);
        let word = o.m.extract(row, 0);
        self.table_words.push((register, word));
        word
    }
}

impl Emit<'_> {
    /// In the first block: every register the program needs, and the views
    /// that are one for the whole program.
    pub fn first_views(&mut self, accesses: &[(&Access, &Def)]) -> Result<(), Refused> {
        for (a, _) in accesses {
            if let Some(on) = a.on {
                self.views.coherent[on.resource.0 as usize] |= a.coherent;
                self.views.atomics_alone[on.resource.0 as usize] = true;
            }
        }
        for on in accesses.iter().filter(|(a, _)| !matches!(a.what, What::Atomic { .. })).filter_map(|(a, _)| a.on) {
            self.views.atomics_alone[on.resource.0 as usize] = false;
        }
        for (on, d) in accesses.iter().flat_map(|(a, d)| a.bindings().map(move |on| (on, d))) {
            if let Some(Place::Slot(slot)) = self.views.places[on.resource.0 as usize] {
                if let Some(table) = slot.table {
                    self.views.table_word(&mut self.o, table.word);
                }
                if on.index.is_none() {
                    self.views.hold_table(slot);
                }
                for of in self.asked_of_the_word(on.resource, slot).into_iter().flatten() {
                    self.views.bind(&mut self.o, BindingClass::Read, of.words, 0, Props::RAW);
                }
                if self.p.resources[on.resource.0 as usize].shape == Shape::Scene && on.index.is_some() {
                    let Some(scene) = slot.scene else {
                        return no_rule("a scene of a computed slot the host says nothing of", d.place);
                    };
                    self.views.bind(&mut self.o, BindingClass::Read, scene.words, 0, Props::RAW);
                }
            } else if on.index.is_some() {
                return no_rule("a view of a register chosen by the program", d.place);
            }
        }
        for (a, d) in accesses {
            // An array of the program has no view.
            let placed = |on: &Binding| self.views.places[on.resource.0 as usize].is_some();
            if let Some(on) = a.on.filter(|on| on.index.is_none() && placed(on)) {
                self.view(on, d, a)?;
            }
            if let Some(how) = a.sampling().filter(|how| how.sampler.index.is_none()) {
                self.sampler(how.sampler, how.against.is_some(), d.place)?;
            }
        }
        Ok(())
    }

    /// What the word of a view's slot is asked for: the bytes in front of its
    /// first one, those of an element, and whether it is one of texels.
    fn asked_of_the_word(&self, r: ResourceId, slot: Slot) -> [Option<StartWords>; 3] {
        let alone = self.views.atomics_alone[r.0 as usize];
        let r = &self.p.resources[r.0 as usize];
        let buffer = matches!(r.class, Class::Read | Class::Write);
        let no_size = r.shape == Shape::Structured { stride: 0 };
        [slot.start.filter(|_| buffer), slot.element.filter(|_| buffer && no_size), slot.texels.filter(|_| buffer && alone)]
    }

    pub fn written(&self, r: ResourceId) -> Written {
        Written { coherent: self.views.coherent[r.0 as usize], ordered: self.p.resources[r.0 as usize].ordered }
    }

    /// The view the access `a` of line `d` is on.
    pub fn view(&mut self, on: Binding, d: &Def, a: &Access) -> Result<View, Refused> {
        let r = &self.p.resources[on.resource.0 as usize];
        let props = match r.class {
            _ if has_texels(r.shape) => self.texel_props(d, a, on),
            _ if r.shape == Shape::Scene => Props::SCENE,
            Class::Constants => Props::constants(CONSTANT_VIEW),
            Class::Read => Props::RAW,
            Class::Write => Props::raw_written(self.written(on.resource)),
            Class::Sampler => return no_rule("a sampler read as a buffer", d.place),
        };
        self.view_for(on, props, d.place)
    }

    /// The sampler a line filters with.
    pub fn sampler(&mut self, on: Binding, compares: bool, place: u32) -> Result<V, Refused> {
        if self.p.resources[on.resource.0 as usize].class != Class::Sampler {
            return no_rule("a filter that is no sampler", place);
        }
        Ok(self.view_for(on, Props::sampler(compares), place)?.handle)
    }

    /// The view a binding names, made once where its index is known.
    fn view_for(&mut self, on: Binding, props: Props, place: u32) -> Result<View, Refused> {
        let same = |m: &&(ResourceId, Option<Value>, Props, View)| (m.0, m.1, m.2) == (on.resource, on.index, props);
        if let Some(&(.., view)) = self.views.made.iter().rev().find(same) {
            return Ok(view);
        }
        let n = on.resource.0 as usize;
        let r = &self.p.resources[n];
        let class = match r.class {
            Class::Constants => BindingClass::Constants,
            Class::Read => BindingClass::Read,
            _ => BindingClass::Write,
        };
        let view = match self.views.places[n].expect("asked for every resource an access names") {
            Place::Register(_) if r.class == Class::Sampler || has_texels(r.shape) || r.shape == Shape::Scene => {
                return no_rule("a texture, a sampler or a scene of a register", place);
            }
            Place::Register(_) if r.ordered => return no_rule("an ordered buffer of a register", place),
            Place::Register(r) => {
                let bytes = if class == BindingClass::Constants { CONSTANT_VIEW } else { 0 };
                let handle = self.views.bind(&mut self.o, class, r, bytes, props);
                View { handle, start: None, on: ROOT_VIEW_ON, scene: None, element: None, texels: None }
            }
            Place::Entry { register, slot } => match self.views.typed(&mut self.o, class, register, props) {
                Some(handle) => {
                    let asked = self.asked_of_the_word(on.resource, slot);
                    let [start, _, texels] = self.numbers(asked, |e, words| e.word_of_entry(slot, words));
                    let texels = texels.map(|is| {
                        let (at, _) = self.heap_slot(on, slot);
                        self.of_texels(on, is, at)
                    });
                    View { handle, start, on: self.starts_on(start), scene: None, element: None, texels }
                }
                None => self.heap_view(on, slot, props),
            },
            Place::Slot(slot) => self.heap_view(on, slot, props),
        };
        self.views.made.push((on.resource, on.index, props, view));
        Ok(view)
    }

    /// What divides the address of a view of a descriptor, with what its word
    /// says stands in front of it.
    fn starts_on(&self, start: Option<V>) -> u32 {
        if start.is_some() { ROOT_VIEW_ON } else { self.host.views_start_on().max(ROOT_VIEW_ON) }
    }

    /// The numbers asked of a slot's word, which is read once.
    fn numbers(
        &mut self,
        asked: [Option<StartWords>; 3],
        mut word_of: impl FnMut(&mut Self, Register) -> V,
    ) -> [Option<V>; 3] {
        let mut read: Option<(Register, V)> = None;
        asked.map(|of| {
            let of = of?;
            let word = match read {
                Some((words, word)) if words == of.words => word,
                _ => word_of(self, of.words),
            };
            read = Some((of.words, word));
            let m = &mut *self.o.m;
            let number = if of.shift == 0 {
                word
            } else {
                let shift = m.i32(of.shift);
                m.bin(Bin::LShr, word, shift)
            };
            let mask = m.i32(of.mask);
            Some(m.bin(Bin::And, number, mask))
        })
    }

    /// The word of a known entry of a table: it is as far from that of the
    /// table's first as the entry says, and the driver takes that into the load.
    fn word_of_entry(&mut self, slot: Slot, words: Register) -> V {
        let table = slot.table.expect("an entry is one of a table");
        let word = self.views.table_word(&mut self.o, table.word);
        let words = self.views.bind(&mut self.o, BindingClass::Read, words, 0, Props::RAW);
        let o = &mut self.o;
        // Slots are whole descriptors: nothing is lost below.
        let shift = o.m.i32(table.shift - 2);
        let first = o.m.bin(Bin::LShr, word, shift);
        let entry = o.m.i32(4 * slot.entry);
        let at = o.m.bin(Bin::Add, first, entry);
        let word = o.raw_load(words, at, clean::Ty::U32, 4);
        o.m.extract(word, 0)
    }

    /// The word of the slot `at`.
    fn word_of_slot(&mut self, at: V, words: Register) -> V {
        let words = self.views.bind(&mut self.o, BindingClass::Read, words, 0, Props::RAW);
        let o = &mut self.o;
        let two = o.m.i32(2);
        let byte = o.m.bin(Bin::Shl, at, two);
        let word = o.raw_load(words, byte, clean::Ty::U32, 4);
        o.m.extract(word, 0)
    }

    /// The written buffer in the slot `at` as one of `R32_UINT` texels, and
    /// whether it is one: `is`, not 0.
    fn of_texels(&mut self, on: Binding, is: V, at: V) -> (V, V) {
        let props = Props::texels(TEXEL_BUFFER, Some(self.written(on.resource)), UNSIGNED, 1);
        let no = self.o.m.i32(0);
        self.views.from_heap = true;
        (self.o.m.cmp(Pred::Ne, is, no), self.o.heap_handle(at, on.per_lane, props))
    }

    /// The slot a binding names, held inside the heap, and the program's number
    /// in it.
    fn heap_slot(&mut self, on: Binding, slot: Slot) -> (V, Option<V>) {
        let index = on.index.map(|i| self.part(i, 0));
        let o = &mut self.o;
        let start = slot.table.map(|table| self.views.table_start(o, table, index.is_none()));
        let held = start.is_some_and(|s| s.1);
        let mut at = start.map(|s| s.0);
        if slot.entry != 0 || at.is_none() && index.is_none() {
            let entry = o.m.i32(slot.entry);
            at = Some(at.map_or(entry, |at| o.m.bin(Bin::Add, at, entry)));
        }
        if let Some(index) = index {
            at = Some(at.map_or(index, |at| o.m.bin(Bin::Add, at, index)));
        }
        let at = at.expect("an entry where there is no table and no index");
        // Holds the read of the start word inside its buffer too.
        let known = held || slot.table.is_none() && index.is_none() && slot.entry <= slot.last;
        let at = if known || slot.last == u32::MAX {
            at
        } else {
            let last = o.m.i32(slot.last);
            o.binary(40, at, last)
        };
        (at, index)
    }

    fn heap_view(&mut self, on: Binding, slot: Slot, props: Props) -> View {
        let (at, index) = self.heap_slot(on, slot);
        let scene = slot.scene.filter(|_| index.is_some()).map(|scene| {
            let word = self.word_of_slot(at, scene.words);
            let is = self.o.m.i32(scene.word);
            self.o.m.cmp(Pred::Eq, word, is)
        });
        let asked = self.asked_of_the_word(on.resource, slot);
        let [start, element, texels] = self.numbers(asked, |e, words| e.word_of_slot(at, words));
        let texels = texels.map(|is| self.of_texels(on, is, at));
        if self.p.resources[on.resource.0 as usize].class == Class::Sampler {
            self.views.samplers = true;
        } else {
            self.views.from_heap = true;
        }
        let starts = self.starts_on(start);
        View { handle: self.o.heap_handle(at, on.per_lane, props), start, on: starts, scene, element, texels }
    }
}
