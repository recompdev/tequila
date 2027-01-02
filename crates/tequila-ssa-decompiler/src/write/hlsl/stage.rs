//! What stands round the body of a stage with an interface: the structures of
//! what goes in and comes out, and how a line reads the one and writes the
//! other.

use super::*;
use crate::clean::{At, Corners, Input, Interpolation, Parameter, Semantic, Strip};

const AXES: [&str; 4] = ["x", "y", "z", "w"];

/// The semantic as the source writes it.
fn semantic(p: &Parameter) -> String {
    let own = match &p.semantic {
        Semantic::Named(n) => n,
        Semantic::Position => "SV_Position",
        Semantic::ClipDistance => "SV_ClipDistance",
        Semantic::CullDistance => "SV_CullDistance",
        Semantic::Layer => "SV_RenderTargetArrayIndex",
        Semantic::Viewport => "SV_ViewportArrayIndex",
        Semantic::VertexId => "SV_VertexID",
        Semantic::InstanceId => "SV_InstanceID",
        Semantic::PrimitiveId => "SV_PrimitiveID",
        Semantic::FrontFace => "SV_IsFrontFace",
        Semantic::SampleIndex => "SV_SampleIndex",
        Semantic::Coverage => "SV_Coverage",
        Semantic::Barycentrics => "SV_Barycentrics",
        Semantic::Target => "SV_Target",
        Semantic::Depth => "SV_Depth",
        Semantic::DepthGreaterEqual => "SV_DepthGreaterEqual",
        Semantic::DepthLessEqual => "SV_DepthLessEqual",
        Semantic::StencilReference => "SV_StencilRef",
        Semantic::CullPrimitive => "SV_CullPrimitive",
    };
    let numbered = matches!(
        p.semantic,
        Semantic::Named(_) | Semantic::ClipDistance | Semantic::CullDistance | Semantic::Target
    );
    if numbered { format!("{own}{}", p.index) } else { own.into() }
}

/// The name of its field: the semantic, as small letters.
pub(super) fn field(p: &Parameter) -> String {
    let s = semantic(p);
    let mut name = s.strip_prefix("SV_").unwrap_or(&s).to_ascii_lowercase();
    // A name with its number behind it is no word of the language.
    if !name.ends_with(|c: char| c.is_ascii_digit()) && matches!(p.semantic, Semantic::Named(_)) {
        name.push('_');
    }
    name
}

/// One line of a structure. `between`: the rasteriser stands on this side.
fn line(p: &Parameter, between: bool) -> String {
    let how = match p.interpolation {
        _ if !between || p.semantic == Semantic::FrontFace => "",
        // What the position is without a word.
        Interpolation::Smooth { perspective: false, at: At::Center } if p.semantic == Semantic::Position => "",
        Interpolation::None | Interpolation::Smooth { perspective: true, at: At::Center } => "",
        Interpolation::Flat => "nointerpolation ",
        Interpolation::Smooth { perspective: true, at: At::Centroid } => "centroid ",
        Interpolation::Smooth { perspective: true, at: At::Sample } => "sample ",
        Interpolation::Smooth { perspective: false, at: At::Center } => "noperspective ",
        Interpolation::Smooth { perspective: false, at: At::Centroid } => "noperspective centroid ",
        Interpolation::Smooth { perspective: false, at: At::Sample } => "noperspective sample ",
    };
    format!("{how}{} {} : {};", type_name(p.ty), field(p), semantic(p))
}

pub(super) fn structure(name: &str, list: &[Parameter], between: bool, out: &mut String) {
    let _ = writeln!(out, "struct {name}\n{{");
    for p in list {
        let _ = writeln!(out, "    {}", line(p, between));
    }
    out.push_str("};\n");
}

impl Writer<'_> {
    /// The structures and the head of `main`.
    pub(super) fn open_stage(&self, out: &mut String) -> Result<(), Unwritten> {
        let (inputs, outputs) = (&self.p.interface.inputs, &self.p.interface.outputs);
        if let Stage::Geometry { takes, vertices, gives } = self.p.stage {
            // The number of the primitive is no part of a vertex.
            let corner: Vec<Parameter> = inputs.iter().filter(|p| p.place.is_some()).cloned().collect();
            structure("I", &corner, false, out);
            structure("O", outputs, true, out);
            let how = match takes {
                Corners::Point => "point",
                Corners::Line => "line",
                Corners::Triangle => "triangle",
                Corners::LineAdjacency => "lineadj",
                Corners::TriangleAdjacency => "triangleadj",
            };
            let to = match gives {
                Strip::Points => "Point",
                Strip::Lines => "Line",
                Strip::Triangles => "Triangle",
            };
            let own = Some(self.inputs()).filter(|t| !t.is_empty()).map_or(String::new(), |t| format!("{t}, "));
            let _ = writeln!(out, "\n{}[maxvertexcount({vertices})]", self.signed());
            let _ = writeln!(out, "void main({own}{how} I i[{}], inout {to}Stream<O> strip)\n{{\n    O o;", takes.count());
            return Ok(());
        }
        let pixel = matches!(self.p.stage, Stage::Pixel { .. });
        if !inputs.is_empty() {
            structure("I", inputs, pixel, out);
        }
        if !outputs.is_empty() {
            structure("O", outputs, !pixel, out);
        }
        let _ = write!(out, "\n{}", self.signed());
        if self.p.stage == (Stage::Pixel { early_depth: true }) {
            out.push_str("[earlydepthstencil]\n");
        }
        let gives = if outputs.is_empty() { "void" } else { "O" };
        let takes = if inputs.is_empty() { "" } else { "I i" };
        let _ = writeln!(out, "{gives} main({takes})\n{{");
        if !outputs.is_empty() {
            // An output no line writes is 0 on a PC, where each has to be written.
            out.push_str(if self.pc.is_some() { "    O o = (O)0;\n" } else { "    O o;\n" });
        }
        Ok(())
    }

    /// The name of the root signature the text has, if it has one.
    pub(super) fn signed(&self) -> &'static str {
        if self.pc.is_some() { "" } else { "[RootSignature(RS)]\n" }
    }

    /// The text that ends a stage's run.
    pub(super) fn returns(&self) -> &'static str {
        let gives = matches!(self.p.stage, Stage::Vertex | Stage::Pixel { .. }) && !self.p.interface.outputs.is_empty();
        if gives { "return o;" } else { "return;" }
    }

    /// An input that is declared: the text without its component, and that.
    pub(super) fn declared(&self, input: Input) -> Option<(String, Option<u8>)> {
        let (number, part) = self.p.interface.input(input)?;
        let p = &self.p.interface.inputs[usize::from(number)];
        let mut name = format!("i.{}", field(p));
        if let Input::AtVertex { vertex, .. } = input {
            if matches!(self.p.stage, Stage::Geometry { .. }) {
                return Some((format!("i[{vertex}].{}", field(p)), (p.ty.width > 1).then_some(part)));
            }
            name = format!("GetAttributeAtVertex({name}, {vertex})");
        }
        Some((name, (p.ty.width > 1).then_some(part)))
    }

    /// The same with its component.
    pub(super) fn declared_part(&self, input: Input) -> Option<String> {
        let (name, part) = self.declared(input)?;
        Some(part.map_or(name.clone(), |k| format!("{name}.{}", AXES[usize::from(k)])))
    }

    /// Several components of one input as `i.texcoord0.xy`.
    pub(super) fn declared_parts(&self, args: &[Value]) -> Option<String> {
        let one = |&v: &Value| match self.p.def(v).op {
            Op::Input(i) => self.declared(i),
            _ => None,
        };
        let all = args.iter().map(one).collect::<Option<Vec<_>>>()?;
        let (name, _) = &all[0];
        let parts = all.iter().map(|(n, k)| (n == name).then_some(*k)?).collect::<Option<Vec<u8>>>()?;
        let Op::Input(first) = self.p.def(args[0]).op else { return None };
        let width = self.p.interface.inputs[usize::from(self.p.interface.input(first)?.0)].ty.width;
        let whole = parts.len() == usize::from(width) && parts.iter().zip(0..).all(|(&k, n)| k == n);
        let parts: String = parts.iter().map(|&k| AXES[usize::from(k)]).collect();
        Some(if whole { name.clone() } else { format!("{name}.{parts}") })
    }

    /// Output `n` gets `v`; of a vector only what the program makes.
    pub(super) fn output(&self, n: u8, v: Value) -> Result<String, Unwritten> {
        self.given(&self.p.interface.outputs[usize::from(n)], "o", v)
    }

    /// The field of `to` for parameter `p` gets `v`.
    pub(super) fn given(&self, p: &Parameter, to: &str, v: Value) -> Result<String, Unwritten> {
        let name = field(p);
        let d = self.p.def(v);
        let missing = |a: Value| self.p.def(a).op == Op::Undefined;
        let width = usize::from(p.ty.width);
        if self.pc.is_some() || d.op != Op::Vector || !d.args[..width].iter().any(|&a| missing(a)) {
            return Ok(format!("{to}.{name} = {};", self.text(v, expr::CHOICE)?));
        }
        let made: Vec<usize> = (0..width).filter(|&k| !missing(d.args[k])).collect();
        let args: Vec<Value> = made.iter().map(|&k| d.args[k]).collect();
        let parts: String = made.iter().map(|&k| AXES[k]).collect();
        let text = match args[..] {
            [] => return Ok(format!("{to}.{name} = ({})0;", type_name(p.ty))),
            [one] => self.text(one, expr::CHOICE)?,
            _ => match self.swizzle(&args)? {
                Some(t) => t,
                None => {
                    let list = args.iter().map(|&a| self.text(a, expr::CHOICE)).collect::<Result<Vec<_>, _>>()?;
                    format!("{}({})", type_name(Ty::of(p.ty.scalar, args.len() as u8)), list.join(", "))
                }
            },
        };
        Ok(format!("{to}.{name}.{parts} = {text};"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{Interface, Place};

    #[test]
    fn a_pixel_reads_its_structure_and_gives_one_back() {
        let at = |row| Some(Place { row, column: 0 });
        let own = |semantic, index, ty, interpolation, place| Parameter { semantic, index, ty, interpolation, place };
        let plain = Interpolation::Smooth { perspective: false, at: At::Center };
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Pixel { early_depth: true };
        b.p.interface = Interface {
            inputs: vec![
                own(Semantic::Position, 0, Ty::of(Scalar::F32, 4), plain, at(0)),
                own(Semantic::Named("UV".into()), 3, Ty::of(Scalar::F32, 2), Interpolation::Flat, at(1)),
            ],
            outputs: vec![own(Semantic::Target, 2, Ty::of(Scalar::F32, 4), Interpolation::None, at(2))],
            primitives: vec![],
        };
        let uv = |part| Input::Parameter { number: 1, part };
        let parts = [uv(1), uv(0)].map(|i| b.input(i, Ty::F32));
        let none = b.make(Op::Undefined, Ty::F32, &[]);
        let whole = b.make(Op::Vector, Ty::of(Scalar::F32, 4), &[parts[0], parts[1], none, parts[0]]);
        b.write(Op::Output(0), &[whole]);
        let p = b.finish();
        let text = print(&p, &Names::default()).unwrap();
        let from = text.find("struct I").unwrap();
        let want = "struct I\n{\n    float4 position : SV_Position;\n    nointerpolation float2 uv3 : UV3;\n};\n\
                    struct O\n{\n    float4 target2 : SV_Target2;\n};\n\n\
                    [RootSignature(RS)]\n[earlydepthstencil]\nO main(I i)\n{\n    O o;\n    \
                    o.target2.xyw = i.uv3.yxy;\n    return o;\n}\n";
        assert_eq!(&text[from..], want);
    }
    #[test]
    fn a_geometry_program_appends_to_its_strip() {
        let own = |semantic, ty, interpolation, row: Option<u8>| {
            Parameter { semantic, index: 0, ty, interpolation, place: row.map(|row| Place { row, column: 0 }) }
        };
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Geometry { takes: Corners::LineAdjacency, vertices: 8, gives: Strip::Lines };
        b.p.interface = Interface {
            inputs: vec![
                own(Semantic::Named("UV".into()), Ty::of(Scalar::F32, 2), Interpolation::None, Some(0)),
                own(Semantic::PrimitiveId, Ty::U32, Interpolation::None, None),
            ],
            outputs: vec![own(Semantic::Named("ID".into()), Ty::of(Scalar::U32, 2), Interpolation::Flat, Some(0))],
            primitives: vec![],
        };
        let id = b.input(Input::PrimitiveId, Ty::U32);
        let y = b.input(Input::AtVertex { number: 0, vertex: 3, part: 1 }, Ty::F32);
        let y = b.make(Op::Bits, Ty::U32, &[y]);
        let both = b.make(Op::Vector, Ty::of(Scalar::U32, 2), &[id, y]);
        b.write(Op::Output(0), &[both]);
        b.write(Op::Emit, &[]);
        b.write(Op::Cut, &[]);
        let text = print(&b.finish(), &Names::default()).unwrap();
        let from = text.find("struct I").unwrap();
        let want = "struct I\n{\n    float2 uv0 : UV0;\n};\nstruct O\n{\n    nointerpolation uint2 id0 : ID0;\n};\n\n\
                    [RootSignature(RS)]\n[maxvertexcount(8)]\n\
                    void main(uint primitive : SV_PrimitiveID, lineadj I i[4], inout LineStream<O> strip)\n{\n    O o;\n    \
                    o.id0 = uint2(primitive, asuint(i[3].uv0.y));\n    strip.Append(o);\n    strip.RestartStrip();\n}\n";
        assert_eq!(&text[from..], want);
    }
}
