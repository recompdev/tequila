//! What the game host calls: a console container in, the shader for this card
//! and this host's root layout out.
//!
//! Plain data both ways. The library keeps nothing between two calls, so two
//! calls with one request give the same bytes, on any threads and in any
//! order. The host owns the caches: a stored shader is right as long as the
//! sources of this library, the container and the rest of the request are.

mod forms;
pub mod layout;
mod rect;

use crate::clean::{Clean, Interface, Parameter, Sampler, Stage};
use crate::read::{self, container, stages::Record, stages::signature::{asks_for_corners, signature}};
use crate::write::dxil::{Faults, Options, RootBinding, Waves, Writer};
use crate::write::pc_forms::Forms;
use crate::effects::{self, Effects};
use crate::pass::checked;
use crate::savings::Savings;
use crate::{Refused, improve};
pub use forms::{Behind, Form, MeshForm, PixelForm, QuadMask};
use layout::Layout;
use std::cell::RefCell;

/// One program asked for.
#[derive(Clone, Copy)]
pub struct Request<'a> {
    /// The console container as the title has it.
    pub container: &'a [u8],
    pub card: Card,
    pub samplers: &'a dyn Samplers,
    pub form: Form<'a>,
    /// What the settings leave out; of a program that draws nothing of it
    /// nothing changes.
    pub without: Effects,
    /// Changes the finished clean program before it is written, or stops it.
    /// The program is checked behind it as behind a pass. Without one nothing
    /// is changed: then a program is as the title has it, faults and all. The
    /// passes EngineHook runs here live in its shader tuning crate.
    pub tune: Option<&'a dyn Fn(&mut Clean) -> Result<(), Stopped>>,
}

/// Whose compiler reads the DXIL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    /// AMD's own.
    Amd,
    /// Mesa's for AMD cards.
    Radv,
    /// NVIDIA's, on its own cards.
    Nvidia,
    /// Intel's, on its own cards: waves of 8, 16 or 32 lanes, as it likes.
    Intel,
    Other,
}

/// What of the card and its driver a program depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Card {
    pub driver: Driver,
    /// The lanes a wave can have, the least and the most.
    pub lanes: (u8, u8),
    /// The driver takes `fma` for `float` (`Options::fused_by_name`).
    pub fused_by_name: bool,
    /// The device says that its point samplers cut the place
    /// (`Faults::points_cut`). NVIDIA's do, whatever they say.
    pub points_cut: bool,
    /// The last slot of a view heap that is smaller than the title's, a null
    /// view: what lies past it reads that one.
    pub last_view: Option<u32>,
    /// The passes that only make a program cheaper and do so with this driver.
    pub savings: Savings,
}

/// What AMD's Windows driver reserves of group memory at a time
/// (`Options::group_block`): tried with 26.12.1. A new driver needs a new try.
pub const AMD_GROUP_BLOCK: u32 = 512;

impl Card {
    /// The host makes a view of a buffer start on the console's own byte, so
    /// no program looks for a rest in the view's word.
    fn exact_starts(&self) -> bool {
        self.driver == Driver::Radv
    }

    /// Whether a view that is no constant one is found faster by its register
    /// than by its slot. Mesa adds start and entry for each register, and for
    /// a slot it leaves the entry to the load.
    fn view_registers(&self) -> bool {
        self.driver != Driver::Radv
    }

    fn options(&self) -> Options {
        let amd = matches!(self.driver, Driver::Amd | Driver::Radv);
        Options {
            forms: Forms { divide_by_reciprocal: true },
            waves: Waves { least: self.lanes.0, most: self.lanes.1, name_32: amd },
            fused_by_name: self.fused_by_name,
            gathers_atomics: self.driver == Driver::Amd,
            masks_same_number: self.driver == Driver::Amd,
            group_block: (self.driver == Driver::Amd).then_some(AMD_GROUP_BLOCK),
            threads_in_quads: self.driver == Driver::Amd,
            threads_in_line: self.driver == Driver::Amd,
            quads_in_line: amd,
            wave_held: true,
            faults: match self.driver {
                Driver::Nvidia => Faults::NVIDIA,
                Driver::Intel => Faults { points_cut: self.points_cut, ..Faults::INTEL },
                _ => Faults { points_cut: self.points_cut, ..Faults::NONE },
            },
            savings: self.savings,
        }
    }
}

/// The host's book of the samplers that programs hold themselves.
pub trait Samplers {
    /// The slot of the sampler heap for `sampler`, the same each time it is
    /// asked. `compares`: the program compares through it.
    fn slot(&self, sampler: &Sampler, compares: bool) -> Result<u32, &'static str>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnSampler {
    pub slot: u32,
    pub sampler: Sampler,
    pub compares: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Compute,
    Vertex,
    Pixel,
    Geometry,
    Mesh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub kind: Kind,
    /// The container D3D12 takes.
    pub dxil: Vec<u8>,
    /// What the DXIL reads of the slots the host books, in the order of the
    /// program's lines.
    pub samplers: Vec<OwnSampler>,
    /// What the root signature has to bind.
    pub bindings: Vec<RootBinding>,
}

/// A program that is not made. The host stops with it; nothing takes its place.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{name}: {why}")]
pub struct Stopped {
    /// One of a few names that stay: what a log is searched by.
    pub name: &'static str,
    pub why: String,
}

/// The name of the stop of a mesh program whose outputs D3D12 has no room for:
/// the host makes the linked forms of the pair ([`PixelForm::linked`],
/// [`MeshForm::linked`]).
pub const NEEDS_LINK: &str = "shader-mesh-needs-link";

impl From<Refused> for Stopped {
    fn from(r: Refused) -> Self {
        use crate::write::dxil::Refused as Write;
        let name = match &r {
            Refused::Read(read::Refused::Container(_)) => "shader-read-container",
            Refused::Read(read::Refused::Code { .. }) => "shader-read-code",
            Refused::Read(read::Refused::NotYet { .. }) => "shader-read-unsupported",
            Refused::Read(read::Refused::Broken(_)) => "shader-read-broken",
            Refused::Broken(_) => "shader-improve-broken",
            Refused::Write(Write::NoRule { .. }) => "shader-write-unsupported",
            Refused::Write(Write::Broken(_) | Write::Module { .. }) => "shader-write-broken",
        };
        Stopped { name, why: r.to_string() }
    }
}

/// The shader of `request`. `writer` lends its memory: a thread that keeps one
/// allocates little per program.
pub fn translate(request: &Request, writer: &mut Writer) -> Result<Answer, Stopped> {
    let native = container::native(request.container).map_err(Refused::from)?;
    let mut p = read::clean(&native).map_err(Refused::from)?;
    leave_out(&mut p, Effects::from_bits(request.without.bits() & effects::drawn_by(request.container).bits()))?;
    let early = matches!(&native.stage, Record::Pixel(r) if r.early_order);
    forms::make(&mut p, &request.form, early).map_err(|why| Stopped { name: "shader-form", why: why.into() })?;
    too_many_outputs(&p, &request.form)?;
    improve::improve_with(&mut p, request.card.savings).map_err(Refused::from)?;
    if let Some(tune) = request.tune {
        tune(&mut p)?;
        checked(&p, "tuning").map_err(Refused::from)?;
    }
    write(&p, request.card, request.samplers, writer)
}

/// The shader of a clean program as it is: the last step of [`translate`], and
/// all of it for whoever holds the program itself.
pub fn write(p: &Clean, card: Card, samplers: &dyn Samplers, writer: &mut Writer) -> Result<Answer, Stopped> {
    let kind = match p.stage {
        Stage::Compute { .. } => Kind::Compute,
        Stage::Vertex => Kind::Vertex,
        Stage::Pixel { .. } => Kind::Pixel,
        Stage::Geometry { .. } => Kind::Geometry,
        Stage::Mesh { .. } => Kind::Mesh,
    };
    let layout = Layout { card, samplers, own: RefCell::default() };
    let shader = writer.write(p, &layout, &card.options()).map_err(Refused::from)?;
    Ok(Answer { kind, dxil: shader.dxil, samplers: layout.own.into_inner(), bindings: shader.bindings })
}

/// The text for a PC compiler of a clean program, bound as [`write`] binds its
/// DXIL, and the samplers it reads of the slots the host books: what a
/// replacement written by hand starts from.
pub fn text(p: &Clean, card: Card, samplers: &dyn Samplers) -> Result<(String, Vec<OwnSampler>), Stopped> {
    let layout = Layout { card, samplers, own: RefCell::default() };
    let text = crate::write::hlsl::pc(p, &layout, &card.options()).map_err(Refused::from)?;
    Ok((text, layout.own.into_inner()))
}

/// Without the effects `asked`, all of which `p` draws.
fn leave_out(p: &mut Clean, asked: Effects) -> Result<(), Stopped> {
    let missing = asked.without(effects::leave_out(p, asked));
    if missing.any() {
        return Err(Stopped { name: "shader-effect-not-found", why: format!("not found in it: {missing:?}") });
    }
    Ok(())
}

/// The geometry program that makes the rectangles of a console rectangle list
/// whole, between the DXIL `vertex` and `pixel` of its pipeline: the list is
/// drawn as triangles, one for each rectangle.
pub fn rectangle_list(vertex: &[u8], pixel: Option<&[u8]>, card: Card, writer: &mut Writer) -> Result<Vec<u8>, Stopped> {
    let of = |dxil: &[u8]| signature(dxil).map_err(|r| Stopped::from(Refused::Read(r)));
    let corners = pixel.map_or(Ok(false), asks_for_corners).map_err(|r| Stopped::from(Refused::Read(r)))?;
    let (vertex, pixel) = (of(vertex)?, pixel.map(of).transpose()?);
    let stop = |why: &str| Stopped { name: "shader-rectangle-list", why: why.into() };
    if corners {
        return Err(stop("the pixel program asks for the corners"));
    }
    own(rect::rectangles(&vertex.interface, pixel.as_ref().map(|p| &p.interface)).map_err(stop)?, card, writer)
}

/// The pixel program of a pipeline without one whose draws have a [`QuadMask`]:
/// it writes nothing and kills what the mask leaves out. `position_row` is where
/// the stage in front has the position.
pub fn masked_nothing(position_row: u8, card: Card, writer: &mut Writer) -> Result<Vec<u8>, Stopped> {
    let mut p = forms::without_lines(Stage::Pixel { early_depth: false }, Interface::default());
    let mask = QuadMask { position_row: Some(position_row), keeps_early: false };
    let form = Form::Pixel(PixelForm { quad_mask: Some(mask), ..PixelForm::default() });
    forms::make(&mut p, &form, false).map_err(|why| Stopped { name: "shader-form", why: why.into() })?;
    own(p, card, writer)
}

/// The DXIL of a program the host itself adds.
fn own(mut p: Clean, card: Card, writer: &mut Writer) -> Result<Vec<u8>, Stopped> {
    improve::improve_with(&mut p, card.savings).map_err(Refused::from)?;
    Ok(write(&p, card, &NoSampler, writer)?.dxil)
}

struct NoSampler;

impl Samplers for NoSampler {
    fn slot(&self, _: &Sampler, _: bool) -> Result<u32, &'static str> {
        Err("a program of the host has no sampler")
    }
}

/// D3D12's most for all that a mesh group makes: a word for each part, and the
/// counts in steps of 32.
const MESH_BYTES: u64 = 32 * 1024;

fn too_many_outputs(p: &Clean, form: &Form) -> Result<(), Stopped> {
    let Stage::Mesh { vertices, primitives, .. } = p.stage else { return Ok(()) };
    let bytes = |list: &[Parameter], most: u32| {
        let parts: u64 = list.iter().map(|a| u64::from(a.ty.width)).sum();
        4 * parts * u64::from(most).next_multiple_of(32)
    };
    let all = bytes(&p.interface.outputs, vertices) + bytes(&p.interface.primitives, primitives);
    if all <= MESH_BYTES {
        return Ok(());
    }
    let linked = matches!(form, Form::Mesh(MeshForm { linked: Some(_), .. }));
    let name = if linked { "shader-mesh-outputs-too-large" } else { NEEDS_LINK };
    Err(Stopped { name, why: format!("a mesh whose outputs take {all} bytes of {MESH_BYTES}") })
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
