//! A gather at a level the program names. D3D12 gathers from the finest level
//! only: the four texels are loaded, or read as one where only the least counts
//! ([`least_texel`]). A load gives 0 past an edge, so this is right for a sampler
//! with a black border and for no other; the rest stays as it is, and the writer
//! refuses it by name.
//!
//! A texture is asked for its size once: a level has half the texels of the one
//! before it, and never none.

use super::least_texel::{self, Found, Least};
use crate::clean::{
    Access, AccessId, Address, Binding, Border, Bound, Clean, Def, Element, Level, Op, Resource, ResourceId, Sampler, Sampling,
    Scalar, Shape, Stmt, Ty, Value, What, Wrap,
};
use crate::edit::{Edit, each_line};
use crate::hash::Map as HashMap;

/// A gather rounds the place to 1/256 of a texel before it takes the corner:
/// half a step here, less the half texel from the corner to the centre.
const CORNER: f32 = 1.0 / 512.0 - 0.5;

/// What gathers further down in a body know already.
#[derive(Default)]
struct Known {
    /// The body the rest is of.
    body: usize,
    /// Width, height, slices and levels of a texture chosen as the program runs.
    chosen: Vec<(Binding, Value)>,
    /// The same of the others: asked where the program begins.
    fixed: Vec<(Binding, Value)>,
    /// The level nearest to a lod, and the texels across and down there.
    levels: Vec<(Binding, Binding, Value, At)>,
    /// The samplers for the least texel, by the title's own.
    least: Vec<(Sampler, Binding)>,
}

#[derive(Clone, Copy)]
struct At {
    level: Value,
    size: [Value; 2],
}

/// What the least texels of gathers from one place at one level share, floats.
#[derive(Clone, Copy)]
struct Shared {
    level: Value,
    /// The lower texel across and down, before an offset.
    low: [Value; 2],
    /// One texel of the level, in places of the picture.
    step: [Value; 2],
}

/// A gather that can be loaded, and what it asks.
struct Asked {
    a: Access,
    channel: u8,
    how: Sampling,
    level: Value,
    on: Binding,
    at: [Option<Value>; 4],
    sampler: Sampler,
}

fn asked(p: &Clean, v: Value) -> Option<Asked> {
    let Op::Access(id) = p.def(v).op else { return None };
    let a = *p.access(id);
    let What::Gather { channel, how } = a.what else { return None };
    let (Level::Exact(level), None, None) = (how.level, how.against, how.least) else { return None };
    let (Some(on), Address::Texel(at)) = (a.on, a.at) else { return None };
    let Shape::Texture2D { samples: false, .. } = p.resources[on.resource.0 as usize].shape else { return None };
    let Bound::Fixed(sampler) = p.resources[how.sampler.resource.0 as usize].bound else { return None };
    black(&sampler).then_some(Asked { a, channel, how, level, on, at, sampler })
}

/// Whether a filter can read the gather: one picture of floats, moved by whole
/// texels that are known.
fn filters(p: &Clean, v: Value) -> bool {
    let Some(asked) = asked(p, v) else { return false };
    let r = &p.resources[asked.on.resource.0 as usize];
    p.ty(v).scalar == Scalar::F32
        && r.element == Element::Float
        && r.shape == Shape::Texture2D { array: false, samples: false }
        && asked.how.offset[..2].iter().flatten().all(|&o| p.constant(o).is_some())
        && least_texel::sampler(&asked.sampler).is_some()
}

/// See [`super::least_samplers`].
pub(super) fn least_samplers(p: &Clean) -> Vec<Sampler> {
    let mut all = Vec::new();
    for v in (0..p.values.len() as u32).map(Value) {
        if let Some(s) = asked(p, v).and_then(|a| least_texel::sampler(&a.sampler))
            && !all.contains(&s)
        {
            all.push(s);
        }
    }
    all
}

pub(super) fn run(p: &mut Clean) -> bool {
    let mut known = Known::default();
    let found = least_texel::find(p, |v| filters(p, v));
    let shared = shared(p, &found, &mut known);
    let changed = each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        if found.gone.contains(&v) {
            e.drop_line();
            return true;
        }
        if let Some(least) = found.ends.get(&v) {
            let asked = asked(e.p, least.gather).expect("found");
            let def = Gather { e, v, a: asked.a }.least(least, &asked, shared[&v], &mut known);
            e.p.values[v.0 as usize] = def;
            return true;
        }
        let Some(Asked { a, channel, how, level, on, at, sampler }) = asked(e.p, v) else { return false };
        known.enter(e.body);
        let mut it = Gather { e, v, a };
        let whole = it.whole(on, &mut known);
        let same = known.levels.iter().find(|l| (l.0, l.1, l.2) == (on, how.sampler, level));
        let At { level, size } = match same {
            Some(l) => l.3,
            None => {
                let made = it.level(level, &sampler, whole);
                known.levels.push((on, how.sampler, level, made));
                made
            }
        };
        let [across, down] = [0, 1].map(|k| it.corners(at[k].expect("checked"), size[k], how.offset[k]));
        let slice = at[2].map(|slice| it.slice(slice, whole));
        // The order of a gather: from the lower left against the clock.
        let texels = [(0, 1), (1, 1), (1, 0), (0, 0)].map(|(x, y)| {
            let at = Address::Texel([Some(across[x]), Some(down[y]), slice, None]);
            let ty = Ty::one(it.e.p.ty(v).scalar);
            it.access(at, What::Load { mask: 1 << channel, level: Some(level) }, ty)
        });
        let d = e.p.values[v.0 as usize];
        e.p.values[v.0 as usize] = Def { op: Op::Vector, args: texels, ..d };
        true
    });
    let main = p.main.0 as usize;
    p.bodies[main].splice(0..0, known.fixed.iter().map(|f| Stmt::Let(f.1)));
    changed
}

/// Writes what least texels share in front of them, for the line of each.
fn shared(p: &mut Clean, found: &Found, known: &mut Known) -> HashMap<Value, Shared> {
    let place = |l: &Least| {
        let asked = asked(p, l.gather).expect("found");
        (asked.on.resource, asked.on.index, asked.how.sampler.resource, asked.level, [asked.at[0], asked.at[1]])
    };
    let fronts = least_texel::fronts(p, found, place);
    let mut all = HashMap::default();
    if fronts.is_empty() {
        return all;
    }
    let mut spot = (usize::MAX, 0);
    each_line(p, |e, _| {
        spot = if spot.0 == e.body { (e.body, spot.1 + 1) } else { (e.body, 0) };
        for (_, ends) in fronts.iter().filter(|f| f.0 == spot) {
            known.enter(e.body);
            let v = ends[0];
            let asked = asked(e.p, found.ends[&v].gather).expect("found");
            let one = Gather { e, v, a: asked.a }.shared(&asked, known);
            all.extend(ends.iter().map(|&v| (v, one)));
        }
        false
    });
    known.enter(usize::MAX);
    all
}

/// Whether what the sampler gives past an edge is 0, and nothing else in it
/// moves the level.
fn black(s: &Sampler) -> bool {
    s.wrap[..2] == [Wrap::Border; 2] && s.border == Border::TransparentBlack && s.lod_bias == 0
}

impl Known {
    /// Forgets what is not the whole program's, in front of another body.
    fn enter(&mut self, body: usize) {
        if self.body != body {
            self.body = body;
            self.chosen.clear();
            self.levels.clear();
        }
    }
}

struct Gather<'e, 'p> {
    e: &'e mut Edit<'p>,
    /// Its line, and what is there.
    v: Value,
    a: Access,
}

impl Gather<'_, '_> {
    fn make(&mut self, op: Op, of: Scalar, args: &[Value]) -> Value {
        self.e.make(op, Ty::one(of), args, self.v)
    }

    fn float(&mut self, x: f32) -> Value {
        self.e.constant(Scalar::F32, x.to_bits())
    }

    /// Another question to the same texture.
    fn access(&mut self, at: Address, what: What, ty: Ty) -> Value {
        let def = self.question(at, what, ty);
        self.e.effect(def)
    }

    fn question(&mut self, at: Address, what: What, ty: Ty) -> Def {
        self.e.p.accesses.push(Access { at, what, ..self.a });
        let op = Op::Access(AccessId(self.e.p.accesses.len() as u32 - 1));
        Def { op, ty, args: [Value::NONE; 4], ..*self.e.p.def(self.v) }
    }

    /// The size of the texture's finest level.
    fn whole(&mut self, on: Binding, known: &mut Known) -> Value {
        let list = if on.index.is_none() { &mut known.fixed } else { &mut known.chosen };
        if let Some(k) = list.iter().find(|k| k.0 == on) {
            return k.1;
        }
        let what = What::Size { level: None, mask: 0b1111 };
        let ty = Ty::of(Scalar::U32, 4);
        let size = if on.index.is_none() {
            let def = self.question(Address::Whole, what, ty);
            self.e.p.add(Def { uniform: true, ..def })
        } else {
            self.access(Address::Whole, what, ty)
        };
        list.push((on, size));
        size
    }

    /// The whole level nearest to `lod` that the texture has.
    fn level(&mut self, lod: Value, s: &Sampler, whole: Value) -> At {
        let least = self.float(f32::from(s.least_lod) / 256.0);
        let most = self.float(f32::from(s.most_lod) / 256.0);
        let lod = self.make(Op::FloatMax, Scalar::F32, &[lod, least]);
        let lod = self.make(Op::FloatMin, Scalar::F32, &[lod, most]);
        let lod = self.make(Op::RoundEven, Scalar::F32, &[lod]);
        let level = self.make(Op::FloatToUnsigned, Scalar::U32, &[lod]);
        let count = self.make(Op::Part(3), Scalar::U32, &[whole]);
        let one = self.e.constant(Scalar::U32, 1);
        let last = self.make(Op::IntSub, Scalar::U32, &[count, one]);
        let level = self.make(Op::UnsignedMin, Scalar::U32, &[level, last]);
        let size = [0, 1].map(|k| {
            let all = self.make(Op::Part(k), Scalar::U32, &[whole]);
            let here = self.make(Op::ShiftRight, Scalar::U32, &[all, level]);
            self.make(Op::UnsignedMax, Scalar::U32, &[here, one])
        });
        At { level, size }
    }

    /// The lower texel along an axis of `size` texels.
    fn corner(&mut self, at: Value, size: Value) -> Value {
        let size = self.make(Op::UnsignedToFloat, Scalar::F32, &[size]);
        let corner = self.float(CORNER);
        let at = self.make(Op::FloatMul, Scalar::F32, &[at, size]);
        let at = self.make(Op::FloatAdd, Scalar::F32, &[at, corner]);
        self.make(Op::FloorToSigned, Scalar::I32, &[at])
    }

    /// The lower and the higher texel.
    fn corners(&mut self, at: Value, size: Value, offset: Option<Value>) -> [Value; 2] {
        let mut low = self.corner(at, size);
        if let Some(offset) = offset.filter(|&v| self.e.p.constant(v) != Some(0)) {
            low = self.make(Op::IntAdd, Scalar::I32, &[low, offset]);
        }
        let one = self.e.constant(Scalar::I32, 1);
        [low, self.make(Op::IntAdd, Scalar::I32, &[low, one])]
    }

    /// What the least texels of gathers like `asked` have in common.
    fn shared(&mut self, asked: &Asked, known: &mut Known) -> Shared {
        let whole = self.whole(asked.on, known);
        let At { level, size } = self.level(asked.level, &asked.sampler, whole);
        let [across, down] = [0, 1].map(|k| {
            let low = self.corner(asked.at[k].expect("checked"), size[k]);
            let low = self.make(Op::SignedToFloat, Scalar::F32, &[low]);
            let size = self.make(Op::UnsignedToFloat, Scalar::F32, &[size[k]]);
            (low, self.make(Op::Reciprocal, Scalar::F32, &[size]))
        });
        let level = self.make(Op::UnsignedToFloat, Scalar::F32, &[level]);
        Shared { level, low: [across.0, down.0], step: [across.1, down.1] }
    }

    /// The last minimum, of one read and what it is of besides.
    fn least(&mut self, least: &Least, asked: &Asked, shared: Shared, known: &mut Known) -> Def {
        let [x, y] = [0, 1].map(|k| {
            let moved = asked.how.offset[k].and_then(|o| self.e.p.constant(o)).map_or(0.0, |o| o as i32 as f32);
            // The edge behind the texel, and its middle.
            let edge = self.float(moved + 1.0);
            let place = match least.counts[k] {
                Some(two) => {
                    let middle = self.float(moved + 0.5);
                    self.make(Op::Select, Scalar::F32, &[two, edge, middle])
                }
                None => edge,
            };
            let place = self.make(Op::FloatAdd, Scalar::F32, &[shared.low[k], place]);
            self.make(Op::FloatMul, Scalar::F32, &[place, shared.step[k]])
        });
        let sampler = self.least_sampler(asked.how.sampler, &asked.sampler, known);
        let how = Sampling { sampler, level: Level::Exact(shared.level), offset: [None; 3], ..asked.how };
        let (at, what) = (Address::Texel([Some(x), Some(y), None, None]), What::Sample { mask: 1 << asked.channel, how });
        let ty = Ty::one(Scalar::F32);
        let Some((&last, others)) = least.others.split_last() else { return self.question(at, what, ty) };
        let mut all = self.access(at, what, ty);
        for &other in others {
            all = self.make(Op::FloatMin, Scalar::F32, &[all, other]);
        }
        self.e.def(Op::FloatMin, ty, &[all, last], self.v)
    }

    /// The title's sampler `own`, for the least texel: one for the program.
    fn least_sampler(&mut self, own: Binding, s: &Sampler, known: &mut Known) -> Binding {
        if let Some(k) = known.least.iter().find(|k| k.0 == *s) {
            return k.1;
        }
        let r = &self.e.p.resources[own.resource.0 as usize];
        let r = Resource { bound: Bound::Fixed(least_texel::sampler(s).expect("checked")), ..r.clone() };
        self.e.p.resources.push(r);
        let made = Binding { resource: ResourceId(self.e.p.resources.len() as u32 - 1), ..own };
        known.least.push((*s, made));
        made
    }

    /// The slice nearest to `at` that the texture has.
    fn slice(&mut self, at: Value, whole: Value) -> Value {
        let at = self.make(Op::RoundEven, Scalar::F32, &[at]);
        let at = self.make(Op::FloatToUnsigned, Scalar::U32, &[at]);
        let count = self.make(Op::Part(2), Scalar::U32, &[whole]);
        let one = self.e.constant(Scalar::U32, 1);
        let last = self.make(Op::IntSub, Scalar::U32, &[count, one]);
        self.make(Op::UnsignedMin, Scalar::U32, &[at, last])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{Build, whole};
    use crate::clean::{Class, Filter, Fold, Sampling, Test, check};

    #[test]
    fn a_texture_is_asked_for_its_size_once() {
        let sampler = Sampler {
            min: Filter::Point,
            mag: Filter::Point,
            mip: Filter::Point,
            anisotropy: 1,
            wrap: [Wrap::Border; 3],
            least_lod: 0,
            most_lod: 4095,
            lod_bias: 0,
            fold: Fold::Average,
            test: Test::Never,
            border: Border::TransparentBlack,
            rounds: false,
        };
        let mut b = Build::new([1; 3]);
        let entry = Bound::Table { slot: 0, dword: 0, count: Some(1) };
        let picture = b.resource(Class::Read, Shape::Texture2D { array: false, samples: false }, entry);
        let sampler = whole(b.resource(Class::Sampler, Shape::Sampler { compares: false }, Bound::Fixed(sampler)));
        let [x, near, far] = [0.3, 1.0, 2.0].map(|x| b.f32(x));
        let [zero, one] = [0, 1].map(|x| b.u32(x));
        let when = b.less(zero, one);
        let gather = |b: &mut Build, level| {
            let how = Sampling { sampler, level: Level::Exact(level), against: None, offset: [None; 3], least: None };
            let at = Address::Texel([Some(x), Some(x), None, None]);
            let four = b.access(Some(whole(picture)), at, What::Gather { channel: 0, how }, Ty::of(Scalar::F32, 4));
            b.line(Stmt::Let(four));
        };
        // Two at one level, one at another, and one in an arm.
        for level in [near, near, far] {
            gather(&mut b, level);
        }
        b.choose(when, |b| gather(b, near), |_| {});
        let mut p = b.finish();
        assert!(run(&mut p));
        assert_eq!(check::check(&p), Ok(()));
        let lines = || p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = *s { Some(p.def(v).op) } else { None });
        let sizes = |op: &Op| matches!(op, Op::Access(a) if matches!(p.access(*a).what, What::Size { .. }));
        assert_eq!(lines().filter(sizes).count(), 1);
        // One shift for each axis and level a body has.
        assert_eq!(lines().filter(|op| *op == Op::ShiftRight).count(), 2 * 3);
    }
}
