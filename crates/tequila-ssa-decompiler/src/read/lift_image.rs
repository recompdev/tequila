//! Textures: the words of the address in the order the console wants them.

use super::super::gfx10::Fields;
use super::resources::Asked;
use super::*;
use crate::clean::{Class, Element, Sampling, Shape};

/// How many coordinates an image has, and its shape.
pub(super) fn shape_of(dim: u8) -> (usize, Shape) {
    match dim {
        0 => (1, Shape::Texture1D { array: false }),
        1 => (2, Shape::Texture2D { array: false, samples: false }),
        2 => (3, Shape::Texture3D),
        3 => (3, Shape::Cube { array: false }),
        4 => (2, Shape::Texture1D { array: true }),
        5 => (3, Shape::Texture2D { array: true, samples: false }),
        6 => (3, Shape::Texture2D { array: false, samples: true }),
        _ => (4, Shape::Texture2D { array: true, samples: true }),
    }
}

/// The address words not yet taken.
struct Words {
    all: std::vec::IntoIter<Value>,
    /// Coordinates are halves of words.
    halves: bool,
    /// Coordinates are floats, else integers.
    floats: bool,
}

fn texel(c: &[Value]) -> Address {
    let mut at = [None; 4];
    c.iter().zip(&mut at).for_each(|(&v, to)| *to = Some(v));
    Address::Texel(at)
}

impl Lift<'_, '_> {
    fn next_word(&self, w: &mut Words) -> Result<Value, Refused> {
        w.all.next().ok_or_else(|| Refused::not_yet(self.at, "an image address with too few words"))
    }

    /// `n` coordinates; halves start in a word of their own.
    fn coordinates(&mut self, w: &mut Words, n: usize) -> Result<Vec<Value>, Refused> {
        let mut out = Vec::new();
        while out.len() < n {
            let v = self.next_word(w)?;
            if !w.halves {
                out.push(v);
                continue;
            }
            for high in [false, true] {
                if out.len() == n {
                    break;
                }
                out.push(if w.floats {
                    let h = self.half(v, high, Scalar::F16);
                    self.push(Op::FromHalf, Ty::F32, &[h], Some(Scalar::F16))
                } else {
                    let h = self.half(v, high, Scalar::U16);
                    let zero = self.constant(0, Scalar::U16);
                    self.push(Op::PackHalves, Ty::U32, &[h, zero], None)
                });
            }
        }
        Ok(out)
    }

    pub(super) fn image(&mut self, inst: &Inst, line: &Line) -> Result<(), Refused> {
        let name = inst.name();
        let Fields::Image { data, addr, rsrc, sampler, dmask, dim, unorm, a16, d16, cache, .. } = &inst.fields else {
            return self.refuse(name);
        };
        // The bit says that the coordinates count texels, and nothing of what
        // the texels hold: every load and store has it.
        if *unorm && sampler.is_some() {
            return self.refuse("a sample whose coordinates count texels");
        }
        let (count, mut shape) = shape_of(*dim);
        let cube = if *dim == 5 && sampler.is_some() && !*a16 && name != "image_get_lod" { self.cube_among(name, addr, line)? } else { None };
        if cube.is_some() {
            shape = Shape::Cube { array: true };
        }
        let atomic = name.contains("_atomic_");
        let store = name.starts_with("image_store");
        // An atomic is on the first word of a texel, or on the first two as one
        // number; one that compares has the words of both its numbers.
        let long = match (atomic, name.contains("cmpswap"), *dmask) {
            (false, ..) | (_, false, 1) | (_, true, 3) => false,
            (_, false, 3) | (_, true, 15) => true,
            _ => return self.refuse("an image atomic on other channels"),
        };
        if atomic && *d16 {
            return self.refuse("an image atomic on halves");
        }
        let ask = Asked {
            shape: Some(shape),
            element: if long { Element::Long } else { Element::Float },
            channels: if atomic { 1 + u8::from(long) } else { 8 - dmask.leading_zeros() as u8 },
            writes: atomic || store,
            class: None,
            elements: false,
        };
        let on = self.resource(rsrc, line, ask)?;
        let plane = match shape {
            Shape::Texture1D { .. } => 1,
            Shape::Texture2D { .. } => 2,
            _ => 3,
        };
        let mut words = Vec::new();
        for op in addr {
            let Operand::Vector { dwords, .. } = *op else { return self.refuse(name) };
            for k in 0..dwords {
                // The register of the slice, which a level does not hang on, has
                // what was left there.
                let nobodys = name == "image_get_lod" && !*a16 && words.len() >= plane;
                words.push(if nobodys { self.word(0) } else { self.operand(op, k, line)? });
            }
        }
        let mut words = Words { all: words.into_iter(), halves: *a16, floats: sampler.is_some() };
        let coherent = self.sees_others(inst, on.resource, cache.glc && !atomic && !store);
        let access = |at: Address, what: What| Access { on: Some(on), at, what, field: None, coherent };
        let n = dmask.count_ones() as u8;
        if let Some(sampler) = sampler {
            let (at, how) = self.sampling(name, shape, count, cube, sampler, &mut words, line)?;
            if name == "image_get_lod" {
                let v = self.access(access(at, What::Lod { how }), Ty::of(Scalar::F32, 2));
                self.now.push(Stmt::Let(v));
                let kept: Vec<u8> = (0..2).filter(|k| dmask >> k & 1 == 1).collect();
                let parts: Vec<Value> =
                    kept.into_iter().map(|k| self.push(Op::Part(k), Ty::F32, &[v], None)).collect();
                self.result(data, &parts, line);
                return Ok(());
            }
            let gather = What::Gather { channel: dmask.trailing_zeros() as u8, how };
            let (what, n) =
                if name.starts_with("image_gather4") { (gather, 4) } else { (What::Sample { mask: *dmask, how }, n) };
            self.loaded(access(at, what), n, *d16, data, line);
            return Ok(());
        }
        if name == "image_get_resinfo" {
            let samples = matches!(shape, Shape::Texture2D { samples: true, .. });
            let level = self.next_word(&mut words)?;
            let level = (!samples).then_some(level);
            let v = self.access(access(Address::Whole, What::Size { level, mask: *dmask }), Ty::of(Scalar::U32, n));
            self.now.push(Stmt::Let(v));
            let mut parts = vec![v];
            if n > 1 {
                parts = (0..n).map(|k| self.push(Op::Part(k), Ty::U32, &[v], None)).collect();
            }
            self.result(data, &parts, line);
            return Ok(());
        }
        if matches!(shape, Shape::Cube { .. }) {
            return self.refuse("a cube read texel by texel");
        }
        // The level is one more coordinate.
        let mip = name.contains("_mip");
        let mut at = self.coordinates(&mut words, count + usize::from(mip))?;
        let level = at.pop_if(|_| mip);
        let at = texel(&at);
        if atomic {
            let words = 1 + u8::from(long);
            let what = self.atomic_what(name, data, words, line)?;
            self.atomic(access(at, what), words, cache.glc.then_some(data), line);
        } else if store && level.is_some() {
            return self.refuse("a write to a level of its own");
        } else if store {
            let value = self.stored(data, n, *d16, line)?;
            self.effect(access(at, What::Store { mask: *dmask, data: value }));
        } else if matches!(name, "image_load" | "image_load_mip") {
            self.loaded(access(at, What::Load { mask: *dmask, level }), n, *d16, data, line);
        } else {
            return self.refuse(name);
        }
        Ok(())
    }

    /// See [`Self::cube_of_an_array`], for the coordinates of a line on an array.
    fn cube_among(&mut self, name: &str, addr: &[Operand], line: &Line) -> Result<Option<([Value; 3], Value)>, Refused> {
        let before = name.split('_').skip(2).map(|t| match t {
            "o" | "b" | "c" => 1,
            "d" | "cd" => 4,
            _ => 0,
        });
        let words = addr.iter().flat_map(|op| {
            let n = if let Operand::Vector { dwords, .. } = *op { dwords } else { 0 };
            (0..n).map(move |k| (op, k))
        });
        let mut c = Vec::new();
        for (op, k) in words.skip(before.sum()).take(3) {
            c.push(self.operand(op, k, line)?);
        }
        let Ok(c) = <[Value; 3]>::try_from(c) else { return Ok(None) };
        self.cube_of_an_array(c)
    }

    /// The sampler, the place and how the level is chosen. In the address:
    /// offset, bias, reference, slopes, coordinates, level.
    fn sampling(
        &mut self,
        name: &str,
        shape: Shape,
        count: usize,
        of_array: Option<([Value; 3], Value)>,
        sampler: &Operand,
        words: &mut Words,
        line: &Line,
    ) -> Result<(Address, Sampling), Refused> {
        let tokens: Vec<&str> = name.split('_').skip(2).collect();
        let has = |t: &str| tokens.contains(&t);
        let shape_of_it = Shape::Sampler { compares: has("c") };
        let ask = Asked { shape: Some(shape_of_it), class: Some(Class::Sampler), ..Asked::BYTES };
        let sampler = self.resource(sampler, line, ask)?;
        let mut how = Sampling { sampler, level: Level::Implicit, against: None, offset: [None; 3], least: None };
        let cube = matches!(shape, Shape::Cube { .. });
        let axes = match shape {
            Shape::Texture1D { .. } => 1,
            Shape::Texture2D { .. } => 2,
            _ => 3,
        };
        if has("o") {
            let o = self.next_word(words)?;
            for (k, to) in how.offset.iter_mut().enumerate().take(axes) {
                let first = 8 * k as u32;
                *to = Some(match self.known(o) {
                    // Six bits with a sign.
                    Some(bits) => self.word(((bits >> first << 26) as i32 >> 26) as u32),
                    None => {
                        let (first, count) = (self.word(first), self.word(6));
                        self.int(Op::SignedField, &[o, first, count])
                    }
                });
            }
        }
        if has("b") {
            // A half where the coordinates are, in a word of its own.
            how.level = Level::Bias(self.coordinates(words, 1)?[0]);
        }
        if has("c") {
            how.against = Some(self.next_word(words)?);
        }
        if has("d") || has("cd") {
            // On the face of a cube; the direction says of what.
            let axes = if cube { 2 } else { axes };
            let mut all = [None; 6];
            for half in 0..2 {
                let c = self.coordinates(words, axes)?;
                c.into_iter().zip(&mut all[half * axes..]).for_each(|(v, to)| *to = Some(v));
            }
            how.level = Level::Slopes(all);
        }
        let last = has("l") || has("cl");
        let mut c = self.coordinates(words, count + usize::from(last))?;
        if let Some(v) = c.pop_if(|_| last) {
            if has("l") {
                how.level = Level::Exact(v);
            } else {
                how.least = Some(v);
            }
        }
        if has("lz") {
            how.level = Level::Zero;
        }
        if cube {
            // The place on a face comes from a direction; so does the face.
            let face = *self.d.p.def(c[2]);
            c = match of_array {
                Some((d, number)) => [d.as_slice(), &[number]].concat(),
                None if face.op == Op::CubeFace => face.args[..3].to_vec(),
                None => return self.refuse("a cube of an array"),
            };
            if let Level::Slopes([Some(sx), Some(tx), Some(sy), Some(ty), ..]) = how.level {
                let d = [c[0], c[1], c[2]];
                let (x, y) = (self.slope_of_direction(d, [sx, tx]), self.slope_of_direction(d, [sy, ty]));
                let (Some(x), Some(y)) = (x, y) else { return self.refuse("slopes on the face of a cube") };
                how.level = Level::Slopes([x[0], x[1], x[2], y[0], y[1], y[2]].map(Some));
            }
        }
        Ok((texel(&c), how))
    }
}
