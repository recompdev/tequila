//! What the program says of itself: the metadata of the module and the parts
//! of the container beside it.

use super::Emit;
use super::ops::{Ops, Props};
use super::signature::Signatures;
use super::view::Bound;
use crate::clean::{Corners, Semantic, Stage, Strip};
use crate::write::dxil::format::{Element, Kind, Md, Pipeline, V, components, container, reaches, signature_part};
use crate::write::dxil::{Register, Says, Shader};

/// Shader model 6.6: views by heap slot.
const MINOR: u32 = 6;
/// 6.7: operations between lanes that count helper lanes.
const MINOR_WITH_HELPERS: u32 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BindingClass {
    Constants,
    Read,
    Write,
}

impl BindingClass {
    /// As a handle's binding numbers it.
    pub(super) fn number(self) -> u8 {
        match self {
            BindingClass::Read => 0,
            BindingClass::Write => 1,
            BindingClass::Constants => 2,
        }
    }

    /// The type of a resource in the pipeline data: raw buffers have one of
    /// their own.
    fn pipeline(self, raw: bool) -> u32 {
        match self {
            BindingClass::Constants => 2,
            BindingClass::Read => 3 + u32::from(raw),
            BindingClass::Write => 6 + u32::from(raw),
        }
    }
}

/// One register the root signature has to have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RootBinding {
    pub class: BindingClass,
    pub register: Register,
}

/// Flags of the entry point.
const EARLY_DEPTH: u64 = 1 << 3;
const RAW_BUFFERS: u64 = 1 << 4;
/// 16-bit types are no hint. A signature says it too, read or not.
const SHORT_IS_SHORT: u64 = 1 << 23;
/// Lines of 16-bit types.
const SHORT_TYPES: u64 = 1 << 5 | SHORT_IS_SHORT;
/// A vertex program chooses the slice or the viewport.
const LAYER_OR_VIEWPORT: u64 = 1 << 9;
const STENCIL_REFERENCE: u64 = 1 << 11;
/// Registers that are written, outside pixel and compute programs.
const WRITES_IN_EVERY_STAGE: u64 = 1 << 16;
/// Operations between lanes.
const WAVES: u64 = 1 << 19;
/// More than [`FEW_WRITTEN`] registers that are written.
const MANY_WRITTEN: u64 = 1 << 15;
const FEW_WRITTEN: usize = 8;
/// Reads of written textures of more than one component.
const TYPED_LOADS: u64 = 1 << 13;
const BARYCENTRICS: u64 = 1 << 22;
/// Ray queries.
const RAY_QUERIES: u64 = 1 << 25;
const WHOLE_64: u64 = 1 << 20;
/// Atomics of 64 bits on a texture, and on a view from the heap.
const LONG_ATOMICS: u64 = 1 << 27;
const LONG_ATOMICS_FROM_HEAP: u64 = 1 << 32;
const RESOURCE_HEAP: u64 = 1 << 30;
const SAMPLER_HEAP: u64 = 1 << 31;
/// Those that are features of the container too, with their bits there.
const FEATURES: [(u64, u64); 14] = [
    (WRITES_IN_EVERY_STAGE, 0x4),
    (MANY_WRITTEN, 0x8),
    (STENCIL_REFERENCE, 0x200),
    (TYPED_LOADS, 0x800),
    (LAYER_OR_VIEWPORT, 0x2000),
    (WAVES, 0x4000),
    (BARYCENTRICS, 0x2_0000),
    (SHORT_TYPES, 0x4_0000),
    (RAY_QUERIES, 0x10_0000),
    (RESOURCE_HEAP, 0x200_0000),
    (SAMPLER_HEAP, 0x400_0000),
    (WHOLE_64, 0x8000),
    (LONG_ATOMICS, 0x40_0000),
    (LONG_ATOMICS_FROM_HEAP, 0x1000_0000),
];

pub(in crate::write::dxil) struct Entry {
    pub flags: u64,
    says: Says,
    kind: Kind,
    /// 0 in a stage without groups.
    threads: [u32; 3],
    signatures: Signatures,
    /// Each with the kind of its resource.
    bindings: Vec<(RootBinding, u32)>,
}

/// Writes the metadata of a finished body.
pub(super) fn describe(e: Emit, main: V) -> Entry {
    let mut flags = stage_flags(&e);
    let kind = kind(&e);
    let Emit { p, mut o, views, signatures, says, .. } = e;
    let o = &mut o;
    if views.from_heap {
        flags |= RESOURCE_HEAP;
    }
    if views.samplers {
        flags |= SAMPLER_HEAP;
    }
    if views.long_atomics {
        flags |= WHOLE_64 | LONG_ATOMICS | LONG_ATOMICS_FROM_HEAP;
    }
    if views.typed_loads {
        flags |= TYPED_LOADS;
    }
    if views.bound.iter().filter(|b| b.class == BindingClass::Write).count() > FEW_WRITTEN {
        flags |= MANY_WRITTEN;
    }
    if views.bound.iter().any(|b| b.props.kind() == Props::RAW.kind()) {
        flags |= RAW_BUFFERS;
    }
    if o.m.has_short_types() {
        flags |= SHORT_TYPES;
    }
    if o.across {
        flags |= WAVES;
    }
    let mut bound = views.bound;
    bound.sort_unstable_by_key(|b| (b.class, b.register));
    let resources = resources(o, &bound);
    if let Some(resources) = resources {
        o.m.named_md("dx.resources", vec![resources]);
    }
    let interface = (kind != Kind::Compute).then(|| interface(o, kind, &signatures));

    let mut tags = Vec::new();
    if flags != 0 {
        let i64 = o.m.int(64);
        let value = o.m.int_const(i64, flags as i64);
        tags.extend([o.m.md_i32(0), o.m.md_value(value)]);
    }
    if let Some(threads) = p.stage.threads() {
        let threads = threads.map(|n| Some(o.m.md_i32(n)));
        let threads = o.m.md_node(threads.to_vec());
        if let Stage::Mesh { vertices, primitives, .. } = p.stage {
            const TRIANGLES: u32 = 2;
            const NO_PAYLOAD: u32 = 0;
            let most = [vertices, primitives, TRIANGLES, NO_PAYLOAD].map(|n| Some(o.m.md_i32(n)));
            let state = [Some(threads)].into_iter().chain(most).collect();
            tags.extend([o.m.md_i32(9), o.m.md_node(state)]);
        } else {
            tags.extend([o.m.md_i32(4), threads]);
        }
    }
    if let Kind::Geometry { takes, gives, vertices, .. } = kind {
        const STREAMS: u32 = 1;
        const INSTANCES: u32 = 1;
        let state = [takes.into(), vertices.into(), STREAMS, gives.into(), INSTANCES].map(|n| Some(o.m.md_i32(n)));
        tags.extend([o.m.md_i32(1), o.m.md_node(state.to_vec())]);
    }
    if let Some(lanes) = says.wave {
        let lanes = o.m.md_i32(lanes.into());
        tags.extend([o.m.md_i32(11), o.m.md_node(vec![Some(lanes)])]);
    }
    let tags = (!tags.is_empty()).then(|| o.m.md_node(tags.into_iter().map(Some).collect()));
    let (main, name) = (o.m.md_value(main), o.m.md_str("main"));
    let entry = o.m.md_node(vec![Some(main), Some(name), interface, resources, tags]);

    let ident = o.m.md_str("shader-decomp");
    let ident = o.m.md_node(vec![Some(ident)]);
    o.m.named_md("llvm.ident", vec![ident]);
    let [one, six, minor] = [1, 6, minor(says)].map(|n| Some(o.m.md_i32(n)));
    let version = o.m.md_node(vec![one, minor]);
    o.m.named_md("dx.version", vec![version]);
    o.m.named_md("dx.valver", vec![version]);
    let model = o.m.md_str(match kind {
        Kind::Pixel { .. } => "ps",
        Kind::Vertex { .. } => "vs",
        Kind::Geometry { .. } => "gs",
        Kind::Compute => "cs",
        Kind::Mesh { .. } => "ms",
    });
    let model = o.m.md_node(vec![Some(model), six, minor]);
    o.m.named_md("dx.shaderModel", vec![model]);
    o.m.named_md("dx.entryPoints", vec![entry]);
    let bindings = bound.iter().map(|b| (RootBinding { class: b.class, register: b.register }, b.props.kind())).collect();
    Entry { flags, says, kind, threads: p.stage.threads().unwrap_or_default(), signatures, bindings }
}

fn minor(says: Says) -> u32 {
    if says.count_helpers { MINOR_WITH_HELPERS } else { MINOR }
}

/// The flags that hang on the stage and its interface.
fn stage_flags(e: &Emit) -> u64 {
    let i = &e.p.interface;
    let writes = |what: &[Semantic]| i.outputs.iter().any(|a| what.contains(&a.semantic));
    let mut flags = if e.queries.is_empty() { 0 } else { RAY_QUERIES };
    if [&i.inputs, &i.outputs, &i.primitives].iter().any(|l| l.iter().any(|a| a.ty.scalar.bits() == 16)) {
        flags |= SHORT_IS_SHORT;
    }
    if e.barycentrics {
        flags |= BARYCENTRICS;
    }
    match e.p.stage {
        Stage::Pixel { early_depth } => {
            if early_depth {
                flags |= EARLY_DEPTH;
            }
            if writes(&[Semantic::StencilReference]) {
                flags |= STENCIL_REFERENCE;
            }
        }
        Stage::Vertex | Stage::Mesh { .. } | Stage::Geometry { .. } => {
            if e.views.bound.iter().any(|b| b.class == BindingClass::Write) {
                flags |= WRITES_IN_EVERY_STAGE;
            }
            if e.p.stage == Stage::Vertex && writes(&[Semantic::Layer, Semantic::Viewport]) {
                flags |= LAYER_OR_VIEWPORT;
            }
        }
        Stage::Compute { .. } => {}
    }
    flags
}

fn kind(e: &Emit) -> Kind {
    let outputs = &e.p.interface.outputs;
    let writes_position = outputs.iter().any(|a| a.semantic == Semantic::Position);
    match e.p.stage {
        Stage::Compute { .. } => Kind::Compute,
        Stage::Vertex => Kind::Vertex { writes_position },
        Stage::Geometry { takes, vertices, gives } => Kind::Geometry {
            takes: match takes {
                Corners::Point => 1,
                Corners::Line => 2,
                Corners::Triangle => 3,
                Corners::LineAdjacency => 6,
                Corners::TriangleAdjacency => 7,
            },
            gives: match gives {
                Strip::Points => 1,
                Strip::Lines => 3,
                Strip::Triangles => 5,
            },
            vertices: vertices as u16,
            writes_position,
        },
        Stage::Pixel { .. } => {
            Kind::Pixel { writes_depth: outputs.iter().any(|a| a.semantic.is_depth()), each_sample: e.per_sample }
        }
        Stage::Mesh { vertices, primitives, .. } => Kind::Mesh {
            vertices: vertices as u16,
            primitives: primitives as u16,
            group_bytes: if e.group.is_some() { e.p.group_bytes.next_multiple_of(4) } else { 0 },
        },
    }
}

/// The three signatures, and which output each input may reach.
fn interface(o: &mut Ops, kind: Kind, s: &Signatures) -> Md {
    let (from, to) = (components(&s.inputs), components(&s.outputs));
    let mut state = vec![from, to];
    if matches!(kind, Kind::Mesh { .. }) {
        state.push(components(&s.primitives));
    }
    state.extend((0..from).flat_map(|_| reaches(to, to)));
    if matches!(kind, Kind::Geometry { .. }) {
        // The three streams that nothing is given to.
        state.extend([0; 3]);
    }
    let ty = o.m.array(state.len() as u32, o.t.i32);
    let state: Vec<V> = state.into_iter().map(|n| o.m.i32(n)).collect();
    let state = o.m.aggregate(ty, &state);
    let state = o.m.md_value(state);
    let state = o.m.md_node(vec![Some(state)]);
    o.m.named_md("dx.viewIdState", vec![state]);
    let lists = [&s.inputs, &s.outputs, &s.primitives].map(|list| signature(o, list));
    o.m.md_node(lists.to_vec())
}

fn signature(o: &mut Ops, list: &[Element]) -> Option<Md> {
    if list.is_empty() {
        return None;
    }
    let mut nodes = Vec::with_capacity(list.len());
    for (id, e) in list.iter().enumerate() {
        const USED: u32 = 3;
        let mut byte = |n: u8| {
            let n = o.m.i8(n);
            Some(o.m.md_value(n))
        };
        let [component, kind, interpolation, width] = [e.component, e.kind, e.interpolation, e.width].map(&mut byte);
        let column = byte(e.place.map_or(u8::MAX, |p| p.1));
        let [id, index, rows, row] =
            [id as u32, e.index, 1, e.place.map_or(u32::MAX, |p| p.0.into())].map(|n| Some(o.m.md_i32(n)));
        let index = Some(o.m.md_node(vec![index]));
        let used = (e.used != 0).then(|| {
            let used = [USED, e.used.into()].map(|n| Some(o.m.md_i32(n)));
            o.m.md_node(used.to_vec())
        });
        let name = Some(o.m.md_str(&e.name));
        let node = vec![id, name, component, kind, index, interpolation, rows, width, row, column, used];
        nodes.push(Some(o.m.md_node(node)));
    }
    Some(o.m.md_node(nodes))
}

/// The lists of the registers read, by class; `None` where there is none.
fn resources(o: &mut Ops, bound: &[Bound]) -> Option<Md> {
    if bound.is_empty() {
        return None;
    }
    let nameless = o.m.md_str("");
    let mut list = |class: BindingClass| {
        let mut nodes = Vec::new();
        for (id, b) in bound.iter().filter(|b| b.class == class).enumerate() {
            let ty = match class {
                BindingClass::Constants => {
                    let words = o.m.array(b.bytes / 4, o.t.i32);
                    o.m.named_struct(&format!("Constants.{}", b.bytes), vec![words])
                }
                BindingClass::Read => o.m.named_struct("struct.ByteAddressBuffer", vec![o.t.i32]),
                BindingClass::Write => o.m.named_struct("struct.RWByteAddressBuffer", vec![o.t.i32]),
            };
            let ptr = o.m.ptr(ty, 0);
            let nowhere = o.m.undef(ptr);
            let nowhere = o.m.md_value(nowhere);
            let [id, space, index, one] = [id as u32, b.register.space, b.register.index, 1].map(|n| Some(o.m.md_i32(n)));
            let mut node = vec![id, Some(nowhere), Some(nameless), space, index, one];
            match class {
                BindingClass::Constants => node.push(Some(o.m.md_i32(b.bytes))),
                // Kind, samples.
                BindingClass::Read => node.extend([b.props.kind(), 0].map(|n| Some(o.m.md_i32(n)))),
                // Kind; coherent, with a counter, ordered.
                BindingClass::Write => {
                    let [coherent, no] = [b.props.is_coherent(), false].map(|is| {
                        let is = o.m.bool(is);
                        Some(o.m.md_value(is))
                    });
                    node.extend([Some(o.m.md_i32(b.props.kind())), coherent, no, no]);
                }
            }
            node.push(b.props.component().filter(|_| class != BindingClass::Constants).map(|component| {
                const COMPONENT: u32 = 0;
                let of = [COMPONENT, component].map(|n| Some(o.m.md_i32(n)));
                o.m.md_node(of.to_vec())
            }));
            nodes.push(Some(o.m.md_node(node)));
        }
        (!nodes.is_empty()).then(|| o.m.md_node(nodes))
    };
    let lists = [BindingClass::Read, BindingClass::Write, BindingClass::Constants].map(&mut list);
    Some(o.m.md_node(vec![lists[0], lists[1], lists[2], None]))
}

impl Entry {
    pub fn counts_helpers(&self) -> bool {
        self.says.count_helpers
    }

    /// The container round `bitcode`.
    pub fn finish(self, bitcode: &[u8]) -> Shader {
        let minor = minor(self.says);
        let features = FEATURES.iter().filter(|f| self.flags & f.0 == f.0).fold(0, |all, f| all | f.1);
        let mut program = Vec::with_capacity(24 + bitcode.len());
        words(&mut program, &[self.kind.number() << 16 | 0x60 | minor, (24 + bitcode.len() as u32) / 4]);
        program.extend(b"DXIL");
        words(&mut program, &[0x100 | minor, 16, bitcode.len() as u32]);
        program.extend(bitcode);
        let Signatures { inputs, outputs, primitives } = &self.signatures;
        let features = u64::to_le_bytes(features);
        let signatures = [
            signature_part(inputs, true, minor),
            signature_part(outputs, false, minor),
            signature_part(primitives, false, minor),
        ];
        let pipeline = self.pipeline();
        let mut parts: Vec<(&[u8; 4], &[u8])> = vec![(b"SFI0", &features), (b"ISG1", &signatures[0]), (b"OSG1", &signatures[1])];
        if matches!(self.kind, Kind::Mesh { .. }) {
            parts.push((b"PSG1", &signatures[2]));
        }
        parts.extend([(b"PSV0", &pipeline[..]), (b"HASH", &[0; 20]), (b"DXIL", &program)]);
        Shader { dxil: container(&parts), bindings: self.bindings.into_iter().map(|b| b.0).collect() }
    }

    /// The pipeline validation part.
    fn pipeline(&self) -> Vec<u8> {
        let resources: Vec<[u32; 6]> = self
            .bindings
            .iter()
            .map(|(b, kind)| {
                let of = b.class.pipeline(*kind == Props::RAW.kind());
                [of, b.register.space, b.register.index, b.register.index, *kind, 0]
            })
            .collect();
        Pipeline {
            kind: self.kind,
            waves: self.says.wave.map_or([0, u32::MAX], |lanes| [u32::from(lanes); 2]),
            threads: self.threads,
            resources: &resources,
            inputs: &self.signatures.inputs,
            outputs: &self.signatures.outputs,
            primitives: &self.signatures.primitives,
        }
        .part()
    }
}

fn words(out: &mut Vec<u8>, words: &[u32]) {
    out.extend(words.iter().flat_map(|w| w.to_le_bytes()));
}
