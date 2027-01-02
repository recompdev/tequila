//! What goes into a vertex program and comes out of it. The console fetches the
//! rows of the input assembler into registers before the program starts; the
//! program exports its position, then rows of the signature by their number.

use super::*;
use crate::clean::{Parameter, Semantic};
use crate::read::stages::Vertex;

/// The vector registers with the vertex's and the instance's number, and those
/// of a program that a geometry program comes behind.
const IDS: [u16; 2] = [0, 3];
const IDS_BEFORE_GEOMETRY: [u16; 2] = [5, 8];

const POSITION: u8 = 12;
const DISTANCES: u8 = 13;
const VALUES: std::ops::Range<u8> = 32..64;

/// Clip and cull distances: a program exports them twice.
#[derive(Debug, Default)]
pub(super) struct Distances {
    /// As the rasteriser gets them.
    pub(super) clips: Vec<Value>,
    /// As a row of the signature.
    pub(super) given: Vec<Value>,
}

/// An output that an export holds, with the words of its components.
pub(super) type Given = (usize, [Option<Value>; 4]);

pub(super) fn is_distance(p: &Parameter) -> bool {
    matches!(p.semantic, Semantic::ClipDistance | Semantic::CullDistance)
}

impl Lift<'_, '_> {
    /// What vector register `n` of a vertex program starts with.
    pub(super) fn vertex_begins(&mut self, v: &Vertex, n: u16) -> Result<Value, Refused> {
        let [vertex, instance] = if v.feeds { IDS_BEFORE_GEOMETRY } else { IDS };
        let made = match n {
            _ if n == vertex => Some(Input::VertexId),
            _ if n == instance => Some(Input::InstanceId),
            _ => None,
        };
        // Where the source has no such number the register is one like any
        // other that the program starts without.
        if let Some(input) = made.filter(|&i| self.d.p.interface.input(i).is_some()) {
            return self.entry(input);
        }
        let column = |first: u8, mask: u8| (0..4u8).find(|k| mask >> k & 1 == 1 && u16::from(first + k) == n);
        let Some((row, column)) = v.fetched.iter().find_map(|f| Some((f.row, column(f.register, f.mask)?))) else {
            // The half a line keeps of a word whose other half it writes.
            return Ok(self.define(Op::Undefined, Ty::U32, &[], None));
        };
        let here = |p: &Parameter| p.place.is_some_and(|at| at.row == row && (at.column..at.column + p.ty.width).contains(&column));
        let inputs = &self.d.p.interface.inputs;
        let Some(number) = inputs.iter().position(here) else {
            return self.refuse("a vertex row that the signature does not list");
        };
        if inputs[number].ty.scalar.bits() != 32 {
            return self.refuse("a vertex row of halves");
        }
        let part = column - inputs[number].place.map_or(0, |at| at.column);
        self.entry(Input::Parameter { number: number as u8, part })
    }

    pub(super) fn vertex_export(&mut self, v: &Vertex, target: u8, src: &[Option<Operand>; 4], compressed: bool, line: &Line) -> Result<(), Refused> {
        if compressed {
            return self.refuse("an export of packed halves");
        }
        let mut words = [None; 4];
        for (to, s) in words.iter_mut().zip(src) {
            *to = s.as_ref().map(|s| self.operand(s, 0, line)).transpose()?;
        }
        match target {
            POSITION => {
                let outputs = &self.d.p.interface.outputs;
                let Some(number) = outputs.iter().position(|p| p.semantic == Semantic::Position) else {
                    return self.refuse("an export that the signature does not list");
                };
                self.give(number, words);
            }
            DISTANCES if self.d.p.interface.outputs.iter().any(is_distance) => self.distances.clips.extend(words.iter().flatten()),
            // A program that gives its position alone still exports one row.
            _ if target == VALUES.start && v.exported.is_empty() => {}
            _ if VALUES.contains(&target) => {
                for given in self.outputs(target - VALUES.start, words)? {
                    self.give_written(given);
                }
            }
            _ => return self.refuse(format!("an export to target {target}")),
        }
        Ok(())
    }

    /// The outputs an export holds.
    pub(super) fn outputs(&mut self, param: u8, words: [Option<Value>; 4]) -> Result<Vec<Given>, Refused> {
        let native = self.native;
        let Some(held) = native.places.get(usize::from(param)) else {
            return self.refuse("an export that the signature does not list");
        };
        let mut all = vec![];
        for h in held {
            let number = usize::from(h.number);
            let ty = self.d.p.interface.outputs[number].ty;
            let mut own = [None; 4];
            for (part, to) in (0..ty.width).zip(&mut own) {
                let (channel, high) = h.at(part);
                let word = words[usize::from(channel)];
                *to = if ty.scalar.bits() == 16 { word.map(|w| self.half(w, high, Scalar::U16)) } else { word };
            }
            all.push((number, own));
        }
        Ok(all)
    }

    /// An output of an export, without the 0, 0, 0, 1 the compiler puts where
    /// the author wrote nothing.
    fn give_written(&mut self, (n, words): Given) {
        let unwritten = self.native.signature.unwritten[n];
        let mut own = words;
        (0..4).filter(|k| unwritten >> k & 1 == 1).for_each(|k| own[k] = None);
        if is_distance(&self.d.p.interface.outputs[n]) {
            self.distances.given.extend(own.iter().flatten());
        }
        if own != [None; 4] {
            self.give(n, own);
        }
    }

    /// Whether the rasteriser gets the distances that the signature lists: a
    /// program says them once.
    pub(super) fn distances_agree(&self) -> Result<(), Refused> {
        // Behind them stands what fills the export.
        if self.distances.clips.starts_with(&self.distances.given) {
            return Ok(());
        }
        Err(Refused::not_yet(0, "a clip distance that is not the value of the vertex"))
    }
}
