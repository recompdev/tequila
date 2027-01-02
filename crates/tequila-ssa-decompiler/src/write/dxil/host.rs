// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What the host answers. The writer knows no root signature and no card.

use super::{Refused, no_rule};
use crate::clean::{Bound, Clean, Op, Resource, ResourceId};
use crate::savings::{Chosen, Savings};
use crate::write::pc_forms::Forms;

/// Where the host binds things. Asked once for each resource a program uses.
pub trait Host {
    /// The constant buffer with the words of the title's root constants
    /// `slot`.
    fn root_constants(&self, slot: u8) -> Register;

    /// Where `resource` is. `chosen`: the program computes which descriptor of
    /// several it takes. A resource the host does not bind is refused by name.
    fn place(&self, resource: &Resource, chosen: bool) -> Result<Place, &'static str>;

    /// What divides the address each view of a descriptor starts at, apart from
    /// what [`Slot::start`] counts. 4: nothing but whole words.
    fn views_start_on(&self) -> u32 {
        4
    }

    /// How to find the points of a triangle a ray hit, which D3D12 does not
    /// give. `None`: a program that asks for one is refused by name.
    fn hit_points(&self) -> Option<HitPoints> {
        None
    }

    /// A number that is 0 in every draw and that no compiler can know
    /// ([`Faults::rows_stale`]). `None`: a graphics program that needs one is
    /// refused by name.
    fn unknown_zero(&self) -> Option<UnknownZero> {
        None
    }
}

/// The first word of a constant buffer, whose bits from `shift` on are always 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownZero {
    pub word: Register,
    pub shift: u32,
}

/// A register of the root signature. Its class is the resource's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Register {
    pub space: u32,
    pub index: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Register(Register),
    Slot(Slot),
    /// A view at an entry of a table the program knows, which has both: the
    /// driver finds the register from the table alone, as the console does,
    /// where the slot is a sum and a shift for each view. A register has one
    /// type, so a view the program also reads as another takes the slot there.
    /// The word of the slot, where [`Slot::start`] has one, is there for every
    /// entry of every table: it is read without a bound.
    Entry { register: Register, slot: Slot },
}

/// A slot of the view heap, or for a sampler of its own heap:
/// `(table word >> shift) + entry`, and the number the program computes on top
/// where it chooses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    /// `None`: the program's number counts from the heap's start.
    pub table: Option<Table>,
    pub entry: u32,
    /// A slot past this one is this one: a null view, or a bound of the heap.
    /// `u32::MAX` where the host needs no bound.
    pub last: u32,
    /// Buffers that are no constants: where the bytes in front of the view's
    /// first one are counted, `None` where there are none.
    pub start: Option<StartWords>,
    /// Of a scene: how to know that a slot the program computes holds one.
    /// `None` where the host cannot say; such a program is refused.
    pub scene: Option<SceneWord>,
    /// Buffers of elements whose size the program does not say: where the bytes
    /// of one are, as the descriptor has them. `None` where the host does not
    /// tell them.
    pub element: Option<StartWords>,
    /// Written buffers of one word per element: where it is said, not 0, that the
    /// descriptor is one of texels. An atomic looks the same on both. `None`
    /// where the host has no such buffer there.
    pub texels: Option<StartWords>,
}

/// The constant buffer whose first word says where the table starts in the
/// heap, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Table {
    pub word: Register,
    pub shift: u32,
    /// Every table the host binds has the entries a program names inside its
    /// heap: held once, so that the last of them is no further than
    /// [`Slot::last`], it is held for all. Where not, a view past `last` is a
    /// case of its own, and each entry is held by itself.
    pub whole: bool,
}

/// A raw buffer with one word per slot, and in it the number `word >> shift &
/// mask`: how many bytes, at most 15, the host's view of the slot starts before
/// the console's, or how many an element has, or whether it is one of texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartWords {
    pub words: Register,
    pub shift: u32,
    pub mask: u32,
}

/// A raw buffer with one word per slot, and the word of a slot that holds a
/// scene and of no other. A trace through a view of another kind is undefined
/// and may hang the card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SceneWord {
    pub words: Register,
    pub word: u32,
}

/// Where the points of the geometries are that change their shape. The title
/// keeps them in two buffers that no record of a geometry names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HitPoints {
    /// A raw buffer of the host.
    pub words: Register,
    /// Which of its words has the heap slot of the deformed points, and which
    /// that of the points of strands.
    pub deformed: u32,
    pub strands: u32,
}

/// What the card and its driver need, for the passes of `lower`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub forms: Forms,
    pub waves: Waves,
    /// A fused sum of a vertex or mesh program is written as `fma`, which DXIL
    /// has for `double` alone. The AMD driver takes it for `float` too, and
    /// splits the `mad` of these stages into two roundings: a position would
    /// not be the one of another pass. The validator refuses it.
    pub fused_by_name: bool,
    /// The driver makes one atomic of those that the lanes of a wave do at one
    /// address, and does not see where the program has done so.
    pub gathers_atomics: bool,
    /// The driver keeps a mask of bits that its own shift loses in front of the
    /// slot of a descriptor, where the slot is said to be one for all lanes.
    pub masks_same_number: bool,
    /// The card reserves group memory in blocks of this many bytes; past the last
    /// one it reads 0 and drops what is written, as the console does. `None`: not
    /// known, and each access is held inside.
    pub group_block: Option<u32>,
    /// The driver starts the threads of a group with an even width and height
    /// quad by quad: four lanes that follow each other are two threads along x
    /// and two along y. Asked to know which thread a wave starts with, where a
    /// group is more than one wave ([`super::lower`], `threads`).
    pub threads_in_quads: bool,
    /// The driver starts the threads of a group that has all of them along x
    /// in the order of their numbers, wave after wave: lane 5 of the second
    /// wave of 64 is thread 69. Read in the code AMD's compiler makes; where
    /// it does not hold a wave finds its first thread by a fold.
    pub threads_in_line: bool,
    /// Lanes 4n to 4n + 3 of a pixel program are one quad, upper left, upper
    /// right, lower left, lower right. So AMD's cards start them, whose slopes
    /// and quad reads are swaps among those four; D3D12 says of a quad which
    /// pixel is which, and nothing of the numbers of their lanes.
    pub quads_in_line: bool,
    /// The device gives a program waves of the size it names. So D3D12 says, and
    /// so the product's hosts do; WARP runs any program on waves of four lanes.
    pub wave_held: bool,
    pub faults: Faults,
    /// Which of the passes that only make a program cheaper run.
    pub savings: Savings,
}

/// What cards of a maker, or their driver, were seen to do otherwise than the
/// console, and than D3D12 says or leaves open. Each has a form of its own that is
/// right on every card and costs something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Faults {
    /// A row of constants whose number the program knows may read as it was in an
    /// older draw, in graphics programs.
    pub rows_stale: bool,
    /// `1 / a` is a digit off where the console's is the nearest one.
    pub reciprocals_off: bool,
    /// A point sampler cuts the place where the console's rounds it. D3D12 allows
    /// both, and a device can say which it does.
    pub points_cut: bool,
    /// No pipeline of a program that adds a negated number to group memory.
    pub negated_adds: bool,
    /// What an operation of the wave gives a helper lane that it does not count
    /// is anything.
    pub helpers_get_nothing: bool,
    /// The compiler takes every float for a number.
    pub nans_dropped: bool,
    /// A meeting of the group waits for lanes that ended, or went another way.
    pub meets_all: bool,
}

impl Faults {
    pub const NONE: Self = Faults {
        rows_stale: false,
        reciprocals_off: false,
        points_cut: false,
        negated_adds: false,
        helpers_get_nothing: false,
        nans_dropped: false,
        meets_all: false,
    };
    /// Seen by other projects on such cards.
    pub const NVIDIA: Self = Faults {
        rows_stale: true,
        reciprocals_off: true,
        points_cut: true,
        negated_adds: true,
        helpers_get_nothing: true,
        nans_dropped: true,
        meets_all: true,
    };
    /// What Intel says of its own cards: "divergent barriers in shaders can
    /// cause hangs" (its guide for the Arc A series, "Additional notes").
    pub const INTEL: Self = Faults { meets_all: true, ..Faults::NONE };
}

impl Chosen for Options {
    fn savings(&self) -> Savings {
        self.savings
    }
}

/// What the module says of itself beside its lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(in crate::write) struct Says {
    /// The lanes of a wave, where the program names them.
    pub wave: Option<u8>,
    /// Operations between lanes count helper lanes: shader model 6.7.
    pub count_helpers: bool,
    pub fused_by_name: bool,
    /// No row of constants is read by a number the driver knows.
    pub rows_unnamed: bool,
    /// Accesses of several words name what divides their address.
    pub aligned: bool,
}

/// The lanes a wave of the card can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waves {
    pub least: u8,
    pub most: u8,
    /// A console wave of 32 is named where the program does not need it: the
    /// AMD driver, left to choose, runs it in waves of 64 and so half as many.
    pub name_32: bool,
}

/// The place of each resource, `None` for one that no line uses or that the
/// program holds itself. `own`: one the host said already.
pub(super) fn places(p: &Clean, host: &dyn Host, own: Option<(ResourceId, Place)>) -> Result<Vec<Option<Place>>, Refused> {
    let mut places = vec![None; p.resources.len()];
    if let Some((r, place)) = own {
        places[r.0 as usize] = Some(place);
    }
    for d in &p.values {
        let Op::Access(a) = d.op else { continue };
        for b in p.access(a).bindings() {
            // An array of the program has no place outside it.
            if matches!(p.resources[b.resource.0 as usize].bound, Bound::Held(_)) {
                continue;
            }
            let place = &mut places[b.resource.0 as usize];
            if place.is_none() {
                // One answer for the resource: an index at any line chooses.
                let all = p.accesses.iter().flat_map(|a| a.bindings());
                let chosen = { all }.any(|o| o.resource == b.resource && o.index.is_some());
                match host.place(&p.resources[b.resource.0 as usize], chosen) {
                    Ok(answer) => *place = Some(answer),
                    Err(why) => return no_rule(why, d.place),
                }
            }
        }
    }
    Ok(places)
}

/// Those of the samplers that the passes put behind the program's resources.
pub(super) fn places_of_more(p: &Clean, host: &dyn Host, places: &mut Vec<Option<Place>>) -> Result<(), Refused> {
    for r in &p.resources[places.len()..] {
        match host.place(r, false) {
            Ok(answer) => places.push(Some(answer)),
            Err(why) => return no_rule(why, u32::MAX),
        }
    }
    Ok(())
}
