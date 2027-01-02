// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! What a texture answers, for the judge of `run`: point and linear filters,
//! wrap, clamp and a border, levels. The components have 32 bits.

use super::Run;
use crate::compute::{from_half, to_half};
use tequila_ssa_decompiler::clean::*;

#[derive(Debug, Clone, PartialEq)]
pub struct Texture {
    /// Of the first level: width, height, depth or slices. A cube has six
    /// slices, one for each face.
    pub size: [u32; 3],
    pub channels: usize,
    /// The components are whole numbers, else floats.
    pub whole: bool,
    /// The words of each level.
    pub levels: Vec<Vec<u32>>,
}

/// How many axes get shorter from level to level.
fn axes(shape: Shape) -> usize {
    if matches!(shape, Shape::Cube { .. }) { 2 } else { shape.axes() }
}

pub fn size_at(shape: Shape, size: [u32; 3], level: usize) -> [u32; 3] {
    std::array::from_fn(|k| if k < axes(shape) { (size[k] >> level).max(1) } else { size[k] })
}

impl Texture {
    /// Fills each component with what `f` says.
    #[allow(dead_code, reason = "for the test that runs the DXIL too")]
    pub fn new(shape: Shape, size: [u32; 3], levels: usize, channels: usize, whole: bool, mut f: impl FnMut() -> u32) -> Self {
        let words = |level| size_at(shape, size, level).iter().product::<u32>() as usize * channels;
        let levels = (0..levels).map(|level| (0..words(level)).map(|_| f()).collect()).collect();
        Texture { size, channels, whole, levels }
    }

    /// Where a texel starts among the words of its level; `None` outside.
    fn place(&self, shape: Shape, level: usize, at: [i64; 3]) -> Option<usize> {
        self.levels.get(level)?;
        let size = size_at(shape, self.size, level);
        let mut place = 0;
        for k in (0..3).rev() {
            if !(0..i64::from(size[k])).contains(&at[k]) {
                return None;
            }
            place = place * size[k] as usize + at[k] as usize;
        }
        Some(place * self.channels)
    }

    /// The words of a texel, 0 outside.
    fn texel(&self, shape: Shape, level: usize, at: [i64; 3]) -> [u32; 4] {
        let place = self.place(shape, level, at);
        std::array::from_fn(|k| place.filter(|_| k < self.channels).map_or(0, |p| self.levels[level][p + k]))
    }
}

/// The texel an address mode names, `None` for the border.
fn wrapped(wrap: Wrap, at: i64, size: i64) -> Option<i64> {
    match wrap {
        Wrap::Wrap => Some(at.rem_euclid(size)),
        Wrap::Clamp => Some(at.clamp(0, size - 1)),
        Wrap::Border => (0..size).contains(&at).then_some(at),
        other => panic!("the address mode {other:?}"),
    }
}

/// The face a direction goes through and the place on it.
fn face(d: [f32; 3]) -> (i64, [f32; 2]) {
    let [x, y, z] = d;
    let [ax, ay, az] = d.map(f32::abs);
    let (face, s, t, long) = if az >= ax && az >= ay {
        if z < 0.0 { (5, -x, -y, az) } else { (4, x, -y, az) }
    } else if ay >= ax {
        if y < 0.0 { (3, x, -z, ay) } else { (2, x, z, ay) }
    } else if x < 0.0 {
        (1, z, -y, ax)
    } else {
        (0, -z, -y, ax)
    };
    (face, [s, t].map(|c| (c / long + 1.0) / 2.0))
}

fn passes(test: Test, reference: f32, texel: f32) -> bool {
    match test {
        Test::Never => false,
        Test::Less => reference < texel,
        Test::Equal => reference == texel,
        Test::LessEqual => reference <= texel,
        Test::Greater => reference > texel,
        Test::NotEqual => reference != texel,
        Test::GreaterEqual => reference >= texel,
        Test::Always => true,
    }
}

/// One look at a texture through a sampler.
struct Look<'a> {
    of: &'a Texture,
    shape: Shape,
    sampler: Sampler,
    /// The axes, then the slice.
    at: [f32; 3],
    offset: [i64; 3],
    against: Option<f32>,
}

impl Look<'_> {
    /// The texels round the point along each axis, and the part of the higher
    /// one. `round`: the four of a gather, else as `linear` says.
    fn near(&self, level: usize, linear: bool) -> ([[i64; 2]; 3], [f32; 3]) {
        let size = size_at(self.shape, self.of.size, level);
        let (mut texels, mut parts) = ([[0; 2]; 3], [0.0; 3]);
        for k in 0..3 {
            if k >= axes(self.shape) {
                let last = i64::from(size[k]) - 1;
                texels[k] = [(self.at[k].round_ties_even() as i64).clamp(0, last); 2];
                continue;
            }
            let at = self.at[k] * size[k] as f32 - if linear { 0.5 } else { 0.0 };
            let low = at.floor() as i64 + self.offset[k];
            texels[k] = [low, low + i64::from(linear)];
            parts[k] = if linear { at - at.floor() } else { 0.0 };
        }
        (texels, parts)
    }

    /// A texel by the address modes, tested where the sampler compares.
    fn texel(&self, level: usize, at: [i64; 3]) -> [f32; 4] {
        let size = size_at(self.shape, self.of.size, level);
        let mut place = Some(at);
        for (k, wrap) in self.sampler.wrap.into_iter().enumerate().take(axes(self.shape)) {
            let one = wrapped(wrap, at[k], size[k].into());
            place = place.zip(one).map(|(mut p, one)| {
                p[k] = one;
                p
            });
        }
        let texel = place.map_or([0.0; 4], |at| self.of.texel(self.shape, level, at).map(f32::from_bits));
        match self.against {
            Some(against) => [f32::from(u8::from(passes(self.sampler.test, against, texel[0]))); 4],
            None => texel,
        }
    }

    fn level(&self, level: usize, linear: bool) -> [f32; 4] {
        let (texels, parts) = self.near(level, linear);
        let mut sum = [0.0; 4];
        for corner in 0..1 << axes(self.shape) {
            let high = |k: usize| corner >> k & 1;
            let weight: f32 = (0..3).map(|k| if high(k) == 1 { parts[k] } else { 1.0 - parts[k] }).product();
            if weight > 0.0 {
                let texel = self.texel(level, std::array::from_fn(|k| texels[k][high(k)]));
                sum = std::array::from_fn(|c| sum[c] + weight * texel[c]);
            }
        }
        sum
    }

    fn sample(&self, lod: f32) -> [f32; 4] {
        let s = &self.sampler;
        let last = self.of.levels.len() - 1;
        let lod = lod.clamp(f32::from(s.least_lod) / 256.0, f32::from(s.most_lod) / 256.0);
        let linear = if lod <= 0.0 { s.mag } else { s.min } == Filter::Linear;
        let lod = lod.clamp(0.0, last as f32);
        if s.mip == Filter::Point {
            return self.level(lod.round_ties_even() as usize, linear);
        }
        let low = lod.floor();
        let (a, b) = (self.level(low as usize, linear), self.level((low as usize + 1).min(last), linear));
        std::array::from_fn(|c| a[c] + (b[c] - a[c]) * (lod - low))
    }
}

/// The lod of the differences in x and in y, in texels.
fn lod(size: [u32; 3], x: [f32; 3], y: [f32; 3]) -> f32 {
    let long = |d: [f32; 3]| (0..3).map(|k| (d[k] * size[k] as f32).powi(2)).sum::<f32>().sqrt();
    long(x).max(long(y)).log2()
}

impl Run<'_> {
    pub(super) fn has_texels(&self, a: &Access) -> bool {
        a.on.is_some_and(|on| {
            let shape = self.p.resources[on.resource.0 as usize].shape;
            !matches!(shape, Shape::Bytes | Shape::Structured { .. } | Shape::Sampler { .. })
        })
    }

    /// The resource a binding names. One of the heap has its number for slot.
    pub(super) fn named(&self, on: Binding, lane: usize) -> usize {
        match (on.index, &self.p.resources[on.resource.0 as usize].bound) {
            (Some(v), Bound::Heap) => self.value(v, lane)[0] as usize,
            (None, _) => on.resource.0 as usize,
            other => panic!("the descriptor {other:?}"),
        }
    }

    fn float(&self, v: Value, lane: usize) -> f32 {
        f32::from_bits(self.value(v, lane)[0])
    }

    /// What the registers of `lane` have of `v`, running or not: nothing where
    /// it did not come by the line that makes it.
    pub(super) fn held(&self, v: Value, lane: usize) -> Option<[u32; 4]> {
        let d = self.p.def(v);
        let ran = &self.ran[v.0 as usize];
        match d.op {
            Op::Join(j) => self.joins[j.0 as usize].get(lane).copied(),
            Op::Part(n) => self.held(d.args[0], lane).map(|all| [all[usize::from(n)], 0, 0, 0]),
            _ if ran.is_empty() || ran.get(lane) == Some(&true) => Some(self.value(v, lane)),
            _ => None,
        }
    }

    /// The differences of `v` between the lanes of the quad, 0 where one of
    /// the two has none.
    fn slopes(&self, v: Value, lane: usize) -> [f32; 2] {
        [1, 2].map(|k| {
            let [a, b] = [0, k].map(|k| self.held(v, (lane & !3) + k));
            a.zip(b).map_or(0.0, |(a, b)| f32::from_bits(b[0]) - f32::from_bits(a[0]))
        })
    }

    pub(super) fn texel_access(&mut self, d: &Def, a: &Access, lane: usize) -> [u32; 4] {
        let on = a.on.unwrap();
        let n = self.named(on, lane);
        let r = &self.p.resources[on.resource.0 as usize];
        let shape = r.shape;
        let pick = |all: [u32; 4], mask: u8| {
            let mut picked = (0..4).filter(|k| mask >> k & 1 == 1).map(|k| all[k]);
            std::array::from_fn(|_| picked.next().unwrap_or(0))
        };
        let own = if let What::Store { data, .. } | What::Atomic { data, .. } = a.what { self.p.ty(data) } else { d.ty };
        // Floats are held in 32 bits.
        let half = own.scalar == Scalar::F16;
        let out = |x: u32| if half { to_half(f32::from_bits(x).into()) } else { x };
        if shape == Shape::Texels {
            let channels = usize::from(r.channels);
            let packed = self.memory.halves.contains(&n);
            let count = self.memory.buffers[n].len() * if packed { 2 } else { 1 } / channels;
            if let What::Size { .. } = a.what {
                return [count as u32, 0, 0, 0];
            }
            let Address::Texel([Some(at), ..]) = a.at else { panic!("the address {:?}", a.at) };
            let at = self.value(at, lane)[0] as usize;
            let word = |k: usize| (k < channels && at < count).then_some(at * channels + k);
            return match a.what {
                What::Load { mask, level: None } if packed => {
                    let half = |w: usize| self.memory.buffers[n][w / 2] >> (16 * (w % 2)) & 0xFFFF;
                    pick(std::array::from_fn(|k| word(k).map_or(0, half)), mask)
                }
                What::Load { mask, level: None } => {
                    pick(std::array::from_fn(|k| word(k).map_or(0, |w| out(self.memory.buffers[n][w]))), mask)
                }
                What::Store { data, .. } => {
                    let data = self.value(data, lane);
                    for (k, data) in data.into_iter().enumerate().take(channels) {
                        if let Some(w) = word(k).filter(|_| packed) {
                            let (old, at) = (&mut self.memory.buffers[n][w / 2], 16 * (w % 2));
                            *old = *old & !(0xFFFF << at) | (data & 0xFFFF) << at;
                        } else if let Some(w) = word(k) {
                            self.memory.buffers[n][w] = if half { (from_half(data) as f32).to_bits() } else { data };
                        }
                    }
                    [0; 4]
                }
                What::Atomic { op, data, against } => {
                    let data = self.value(data, lane)[0];
                    let against = against.map(|v| self.value(v, lane)[0]);
                    let Some(w) = word(0) else { return [0; 4] };
                    let old = self.memory.buffers[n][w];
                    self.memory.buffers[n][w] = super::atomic(op, old, data, against);
                    [old, 0, 0, 0]
                }
                what => panic!("the access {what:?} to a typed buffer"),
            };
        }
        let of = &self.memory.textures.iter().find(|t| t.0 == n).unwrap_or_else(|| panic!("no texture {n}")).1;
        if let What::Size { level, mask } = a.what {
            let level = level.map_or(0, |v| self.value(v, lane)[0]) as usize;
            let size = size_at(shape, of.size, level);
            let mut all = [size[0], size[1], size[2], if r.class == Class::Write { 1 } else { of.levels.len() as u32 }];
            match shape {
                Shape::Texture1D { array: true } => all = [size[0], size[2], size[2], all[3]],
                Shape::Cube { .. } => all[2] /= 6,
                _ => {}
            }
            return pick(all, mask);
        }
        let Address::Texel(at) = a.at else { panic!("the address {:?}", a.at) };
        // The slice of a one-dimensional array is behind an axis it has not.
        let spread = |x: [Option<Value>; 4]| match shape {
            Shape::Texture1D { array: true } => [x[0], None, x[1]],
            _ => [x[0], x[1], x[2]],
        };
        let whole = spread(at).map(|v| v.map_or(0, |v| i64::from(self.value(v, lane)[0] as i32)));
        let Some(how) = a.sampling() else {
            let level = if let What::Load { level: Some(v), .. } = a.what { self.value(v, lane)[0] } else { 0 };
            let place = of.place(shape, level as usize, whole);
            return match a.what {
                What::Load { mask, .. } => pick(of.texel(shape, level as usize, whole).map(out), mask),
                What::Store { data, .. } => {
                    let data = self.value(data, lane);
                    let of = &mut self.memory.textures.iter_mut().find(|t| t.0 == n).unwrap().1;
                    for (k, data) in data.into_iter().enumerate().take(of.channels) {
                        if let Some(p) = place {
                            of.levels[0][p + k] = if half { (from_half(data) as f32).to_bits() } else { data };
                        }
                    }
                    [0; 4]
                }
                What::Atomic { op, data, against } => {
                    let data = self.value(data, lane)[0];
                    let against = against.map(|v| self.value(v, lane)[0]);
                    let of = &mut self.memory.textures.iter_mut().find(|t| t.0 == n).unwrap().1;
                    let Some(word) = place.map(|p| &mut of.levels[0][p]) else { return [0; 4] };
                    let old = *word;
                    *word = super::atomic(op, old, data, against);
                    [old, 0, 0, 0]
                }
                what => panic!("the access {what:?} to a texture"),
            };
        };
        let sampler = self.named(how.sampler, lane);
        let Bound::Fixed(sampler) = self.p.resources[sampler].bound else { panic!("a sampler of the host") };
        let mut place = spread(at).map(|v| v.map_or(0.0, |v| self.float(v, lane)));
        if matches!(shape, Shape::Cube { .. }) {
            let (face, [s, t]) = face(place);
            let last = (of.size[2] / 6 - 1) as f32;
            let cube = at[3].map_or(0.0, |v| self.float(v, lane)).round_ties_even().clamp(0.0, last);
            place = [s, t, face as f32 + 6.0 * cube];
        }
        let offset = how.offset.map(|v| v.map_or(0, |v| i64::from(self.value(v, lane)[0] as i32)));
        let against = how.against.map(|v| self.float(v, lane));
        let look = Look { of, shape, sampler, at: place, offset, against };
        let axes = shape.axes();
        let implicit = |bias: f32| {
            let slopes: Vec<[f32; 2]> = at.iter().flatten().take(axes).map(|&v| self.slopes(v, lane)).collect();
            let all = |n: usize| std::array::from_fn(|k| slopes.get(k).map_or(0.0, |s| s[n]));
            lod(of.size, all(0), all(1)) + bias
        };
        let level = match how.level {
            Level::Zero => 0.0,
            Level::Exact(v) => self.float(v, lane),
            Level::Implicit => implicit(0.0),
            Level::Bias(v) => implicit(self.float(v, lane)),
            Level::Slopes(all) => {
                let half = |n: usize| std::array::from_fn(|k| if k < axes { self.float(all[n * axes + k].unwrap(), lane) } else { 0.0 });
                lod(of.size, half(0), half(1))
            }
        };
        let level = how.least.map_or(level, |v| level.max(self.float(v, lane)));
        match a.what {
            What::Sample { mask, .. } => pick(look.sample(level).map(|x| out(x.to_bits())), if against.is_some() { 1 } else { mask }),
            What::Gather { channel, .. } => {
                let level = level.max(0.0).round_ties_even().min(of.levels.len() as f32 - 1.0) as usize;
                let ([x, y, z], _) = look.near(level, true);
                [(0, 1), (1, 1), (1, 0), (0, 0)].map(|(i, j)| {
                    let texel = look.texel(level, [x[i], y[j], z[0]]);
                    out(texel[usize::from(channel)].to_bits())
                })
            }
            what => panic!("the access {what:?} to a texture"),
        }
    }
}
