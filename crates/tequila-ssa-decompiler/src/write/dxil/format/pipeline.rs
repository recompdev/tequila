//! The pipeline validation data (`PSV0`): what the runtime knows of a program
//! without reading its code.

use super::signature::{Element, pipeline as lists, rows};
use super::words;

/// The program's kind and what each kind says of itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Pixel { writes_depth: bool, each_sample: bool },
    Vertex { writes_position: bool },
    Compute,
    Mesh { vertices: u16, primitives: u16, group_bytes: u32 },
    /// The primitive and the strip by the numbers of the format.
    Geometry { takes: u8, gives: u8, vertices: u16, writes_position: bool },
}

impl Kind {
    /// The stage, as the header of a program numbers it.
    pub fn number(self) -> u32 {
        match self {
            Kind::Pixel { .. } => 0,
            Kind::Vertex { .. } => 1,
            Kind::Geometry { .. } => 2,
            Kind::Compute => 5,
            Kind::Mesh { .. } => 13,
        }
    }
}

pub(crate) struct Pipeline<'a> {
    pub kind: Kind,
    /// Lanes of a wave, least and most.
    pub waves: [u32; 2],
    /// 0 in a stage without groups.
    pub threads: [u32; 3],
    /// Type, space, first and last register, kind and flags of each binding.
    pub resources: &'a [[u32; 6]],
    pub inputs: &'a [Element],
    pub outputs: &'a [Element],
    pub primitives: &'a [Element],
}

impl Pipeline<'_> {
    pub fn part(&self) -> Vec<u8> {
        const INFO: usize = 48;
        const TRIANGLES: u8 = 2;
        let mut info = [0; INFO];
        match self.kind {
            Kind::Pixel { writes_depth, each_sample } => info[..2].copy_from_slice(&[writes_depth.into(), each_sample.into()]),
            Kind::Vertex { writes_position } => info[0] = writes_position.into(),
            Kind::Compute => {}
            Kind::Geometry { takes, gives, vertices, writes_position } => {
                const STREAMS: u8 = 1;
                (info[0], info[4], info[8], info[12]) = (takes, gives, STREAMS, writes_position.into());
                info[26..28].copy_from_slice(&vertices.to_le_bytes());
            }
            Kind::Mesh { vertices, primitives, group_bytes } => {
                info[..4].copy_from_slice(&group_bytes.to_le_bytes());
                info[12..14].copy_from_slice(&vertices.to_le_bytes());
                info[14..16].copy_from_slice(&primitives.to_le_bytes());
                info[26] = rows(self.primitives) as u8;
                info[27] = TRIANGLES;
                info[30] = self.primitives.len() as u8;
            }
        }
        for (to, lanes) in info[16..24].as_chunks_mut::<4>().0.iter_mut().zip(self.waves) {
            *to = lanes.to_le_bytes();
        }
        info[24] = self.kind.number() as u8;
        info[28] = self.inputs.len() as u8;
        info[29] = self.outputs.len() as u8;
        info[31] = rows(self.inputs) as u8;
        info[32] = rows(self.outputs) as u8;
        for (to, n) in info[36..].as_chunks_mut::<4>().0.iter_mut().zip(self.threads) {
            *to = n.to_le_bytes();
        }
        let mut out = Vec::new();
        words(&mut out, &[INFO as u32]);
        out.extend(info);
        words(&mut out, &[self.resources.len() as u32]);
        if !self.resources.is_empty() {
            words(&mut out, &[24]);
        }
        for r in self.resources {
            words(&mut out, r);
        }
        lists(&mut out, self.inputs, self.outputs, self.primitives);
        out
    }
}
