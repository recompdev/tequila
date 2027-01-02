//! Memory accesses: resource, address and type in one place. The lanes that do
//! one are those inside the statement that holds its line.

use super::{Query, ResourceId, Value};

/// An index into [`super::Clean::accesses`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccessId(pub u32);

/// A resource, or one of an array or of the heap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub resource: ResourceId,
    /// Which descriptor, counted from the resource's first: the heap index for
    /// [`super::Bound::Heap`]. `None`: the resource is one descriptor.
    pub index: Option<Value>,
    /// Lanes may have different ones at this line.
    pub per_lane: bool,
}

/// `value + fixed` bytes, or `fixed` alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Offset {
    pub value: Option<Value>,
    pub fixed: u32,
}

/// Where in the resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Address {
    /// Constant buffers, raw buffers and group memory: a byte address.
    Bytes(Offset),
    /// Structured buffers: element, byte in it.
    Element { index: Value, byte: Offset },
    /// Typed buffers and textures: the texel or the coordinates, as many as the
    /// shape has ([`super::Shape::coordinates`]), the array slice behind the
    /// others and the number of a sample last; of a cube the direction. Integers
    /// for a load or a store, floats for a sample.
    Texel([Option<Value>; 4]),
    /// Nothing: the size of a resource.
    Whole,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Atomic {
    Add,
    Sub,
    And,
    Or,
    Xor,
    UnsignedMin,
    UnsignedMax,
    SignedMin,
    SignedMax,
    Swap,
    /// Stores `data` where the old value equals `against`.
    CompareSwap,
}

/// How a sample chooses its level, and what it adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sampling {
    pub sampler: Binding,
    pub level: Level,
    /// The reference of a depth comparison.
    pub against: Option<Value>,
    /// Texels added per axis, signed; `None` past the shape's axes and where
    /// there is no offset.
    pub offset: [Option<Value>; 3],
    /// The finest level allowed.
    pub least: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// From the quad's differences.
    Implicit,
    Bias(Value),
    /// The lod itself.
    Exact(Value),
    Zero,
    /// The differences in x and behind them those in y, one for each axis of
    /// the shape ([`super::Shape::axes`]), of a cube for the direction.
    Slopes([Option<Value>; 6]),
}

/// A ray and what it may meet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trace {
    pub query: Query,
    /// The ray flags the program itself holds, as D3D12 numbers them.
    pub flags: u32,
    /// Flags known only at run time, beside those.
    pub more: Option<Value>,
    /// An instance is met where its mask and this one share a bit of 8.
    pub mask: Value,
    /// Origin, nearest distance, direction, farthest distance.
    pub ray: [Value; 8],
    /// The walk stops after this many steps, a number of the console's walk.
    pub limit: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// Reads `Def::ty`. From a texture or typed buffer the components `mask`
    /// picks, in order.
    Load { mask: u8, level: Option<Value> },
    /// Writes `data`, a value of as many components as the access has.
    Store { mask: u8, data: Value },
    /// Reads the old value and writes the new; [`super::Stmt::Let`] where the
    /// old one is read, else `Do`. On a resource of [`super::Element::Long`] all
    /// of them are the two words of one number, the low one first.
    Atomic { op: Atomic, data: Value, against: Option<Value> },
    Sample { mask: u8, how: Sampling },
    /// One channel of the four texels around the point.
    Gather { channel: u8, how: Sampling },
    /// The lod a sample would take: clamped, unclamped.
    Lod { how: Sampling },
    /// Starts a ray query on a [`super::Shape::Scene`].
    Trace(Trace),
    /// Width, height, depth or slices, levels or samples: the components `mask`
    /// picks. A one-dimensional array has its slices at the second, and at the
    /// third too.
    Size { level: Option<Value>, mask: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    /// `None`: group memory.
    pub on: Option<Binding>,
    pub at: Address,
    pub what: What,
    /// The field of [`super::Resource::layout`] it reads or writes, where the
    /// address stays inside one.
    pub field: Option<u32>,
    /// Sees what other groups wrote, and is seen by them, within a dispatch.
    pub coherent: bool,
}

impl Access {
    /// Calls `f` with each value the access reads.
    pub fn each_value(&self, mut f: impl FnMut(Value)) {
        let mut copy = *self;
        copy.each_value_mut(|v| f(*v));
    }

    /// The same, to replace them.
    pub fn each_value_mut(&mut self, mut f: impl FnMut(&mut Value)) {
        fn all<'a>(list: impl IntoIterator<Item = &'a mut Option<Value>>, f: &mut impl FnMut(&mut Value)) {
            list.into_iter().flatten().for_each(f);
        }
        if let Some(b) = &mut self.on {
            all([&mut b.index], &mut f);
        }
        match &mut self.at {
            Address::Bytes(o) => all([&mut o.value], &mut f),
            Address::Element { index, byte } => {
                f(index);
                all([&mut byte.value], &mut f);
            }
            Address::Texel(at) => all(at, &mut f),
            Address::Whole => {}
        }
        let how = match &mut self.what {
            What::Load { level, .. } | What::Size { level, .. } => return all([level], &mut f),
            What::Store { data, .. } => return f(data),
            What::Trace(t) => {
                f(&mut t.mask);
                t.ray.iter_mut().for_each(&mut f);
                return all([&mut t.more, &mut t.limit], &mut f);
            }
            What::Atomic { data, against, .. } => {
                f(data);
                return all([against], &mut f);
            }
            What::Sample { how, .. } | What::Gather { how, .. } | What::Lod { how } => how,
        };
        all([&mut how.sampler.index, &mut how.against, &mut how.least], &mut f);
        all(&mut how.offset, &mut f);
        match &mut how.level {
            Level::Implicit | Level::Zero => {}
            Level::Bias(v) | Level::Exact(v) => f(v),
            Level::Slopes(s) => all(s, &mut f),
        }
    }

    /// How it samples, where it does.
    pub fn sampling(&self) -> Option<&Sampling> {
        match &self.what {
            What::Sample { how, .. } | What::Gather { how, .. } | What::Lod { how } => Some(how),
            _ => None,
        }
    }

    /// The resource and the sampler it names.
    pub fn bindings(&self) -> impl Iterator<Item = Binding> {
        self.on.into_iter().chain(self.sampling().map(|how| how.sampler))
    }

    /// Does something beside giving a value.
    pub fn acts(&self) -> bool {
        self.writes() || matches!(self.what, What::Trace(_))
    }

    pub fn writes(&self) -> bool {
        matches!(self.what, What::Store { .. } | What::Atomic { .. })
    }
}
