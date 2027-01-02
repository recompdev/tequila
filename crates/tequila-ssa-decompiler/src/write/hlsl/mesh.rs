//! What a mesh program has beside a compute program: the arrays it fills, how
//! much of them it says to use, and the lines that fill them.

use super::stage::structure;
use super::*;

impl Writer<'_> {
    /// The structures and the head of `main`.
    pub(super) fn open_mesh(&self, out: &mut String) {
        let Stage::Mesh { threads: [x, y, z], vertices, primitives } = self.p.stage else { return };
        let of = &self.p.interface;
        structure("V", &of.outputs, true, out);
        let mut takes: Vec<String> = Some(self.inputs()).filter(|t| !t.is_empty()).into_iter().collect();
        takes.push(format!("out vertices V vertices[{vertices}]"));
        takes.push(format!("out indices uint3 triangles[{primitives}]"));
        if !of.primitives.is_empty() {
            structure("P", &of.primitives, false, out);
            takes.push(format!("out primitives P primitives[{primitives}]"));
        }
        let _ = writeln!(out, "\n{}[outputtopology(\"triangle\")]\n[numthreads({x}, {y}, {z})]", self.signed());
        let _ = writeln!(out, "void main({})\n{{", takes.join(", "));
    }

    /// The line of an operation that only a mesh program has.
    pub(super) fn mesh_line(&self, v: Value) -> Result<Option<String>, Unwritten> {
        let d = self.p.def(v);
        let text = |v: Value| self.text(v, expr::CHOICE);
        let [a, b, c, e] = d.args;
        Ok(Some(match d.op {
            Op::MeshCounts => format!("SetMeshOutputCounts({}, {});", text(a)?, text(b)?),
            Op::Triangle => match self.swizzle(&[b, c, e])? {
                Some(all) => format!("triangles[{}] = {all};", text(a)?),
                None => format!("triangles[{}] = uint3({}, {}, {});", text(a)?, text(b)?, text(c)?, text(e)?),
            },
            Op::VertexOutput(n) => {
                self.given(&self.p.interface.outputs[usize::from(n)], &format!("vertices[{}]", text(a)?), b)?
            }
            Op::PrimitiveOutput(n) => {
                self.given(&self.p.interface.primitives[usize::from(n)], &format!("primitives[{}]", text(a)?), b)?
            }
            _ => return Ok(None),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::Build;
    use crate::clean::{At, Input, Interface, Interpolation, Parameter, Place, Semantic};

    #[test]
    fn a_mesh_says_its_counts_and_fills_its_arrays() {
        let own = |semantic, ty, interpolation, row| {
            Parameter { semantic, index: 0, ty, interpolation, place: Some(Place { row, column: 0 }) }
        };
        let smooth = |perspective| Interpolation::Smooth { perspective, at: At::Center };
        let mut b = Build::new([1; 3]);
        b.p.stage = Stage::Mesh { threads: [32, 1, 1], vertices: 64, primitives: 126 };
        b.p.interface = Interface {
            inputs: vec![],
            outputs: vec![
                own(Semantic::Position, Ty::of(Scalar::F32, 4), smooth(false), 0),
                own(Semantic::Named("UV".into()), Ty::of(Scalar::F32, 2), smooth(true), 1),
            ],
            primitives: vec![],
        };
        let index = b.input(Input::GroupIndex, Ty::U32);
        let (three, one, x) = (b.u32(3), b.u32(1), b.f32(0.5));
        let none = b.make(Op::Undefined, Ty::F32, &[]);
        let next = b.make(Op::IntAdd, Ty::U32, &[index, one]);
        b.write(Op::MeshCounts, &[three, one]);
        let uv = b.make(Op::Vector, Ty::of(Scalar::F32, 2), &[none, x]);
        b.write(Op::VertexOutput(1), &[index, uv]);
        b.write(Op::Triangle, &[index, index, next, three]);
        let text = print(&b.finish(), &Names::default()).unwrap();
        let from = text.find("struct V").unwrap();
        let want = "struct V\n{\n    float4 position : SV_Position;\n    float2 uv0 : UV0;\n};\n\n\
                    [RootSignature(RS)]\n[outputtopology(\"triangle\")]\n[numthreads(32, 1, 1)]\n\
                    void main(uint index : SV_GroupIndex, out vertices V vertices[64], out indices uint3 triangles[126])\n{\n    \
                    SetMeshOutputCounts(3, 1);\n    vertices[index].uv0.y = 0.5;\n    \
                    triangles[index] = uint3(index, index + 1, 3);\n}\n";
        assert_eq!(&text[from..], want);
    }
}
