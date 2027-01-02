//! The clean program: what a console shader computes, with nothing left of the
//! machine it ran on. No register, no EXEC, no console field.
//!
//! - A [`Value`] has one definition ([`Def`]), a type and a width.
//! - The body is a tree of [`Stmt`]s. A lane runs a line when it is inside the
//!   statement that holds it; there is no mask to keep.
//! - The order of effects and of memory reads is the order of the lines.
//! - What differs by the way control came is a [`Join`]: a named place that
//!   `Set` fills and `Op::Join` reads.
//!
//! Values, joins, accesses and bodies live in flat arrays and are named by
//! small indexes, so a pass edits in place. [`check::check`] proves the rules.

pub mod check;
mod interface;
mod memory;
mod op;
mod program;
pub mod text;
mod turns;

pub use interface::{At, Interface, Interpolation, Parameter, Place, Semantic};
pub use memory::{Access, AccessId, Address, Atomic, Binding, Level, Offset, Sampling, Trace, What};
pub use op::{Compare, Hit, Info, Input, Kind, Lanes, Op, Query, Scan, Which};
pub use program::{
    Border, Bound, Class, Corners, Element, Field, FieldShape, Filter, FloatMode, Fold, Resource, ResourceId, RootKind,
    RootSlot, Sampler, Shape, Stage, Strip, Test, Wrap,
};
pub use turns::each_line;

/// The kind of one component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scalar {
    /// True or false in this lane.
    Bool,
    U32,
    I32,
    F32,
    U16,
    I16,
    F16,
}

impl Scalar {
    /// 1 for a condition.
    pub const fn bits(self) -> u32 {
        match self {
            Scalar::Bool => 1,
            Scalar::U32 | Scalar::I32 | Scalar::F32 => 32,
            Scalar::U16 | Scalar::I16 | Scalar::F16 => 16,
        }
    }

    pub const fn is_int(self) -> bool {
        matches!(self, Scalar::U32 | Scalar::I32 | Scalar::U16 | Scalar::I16)
    }

    pub const fn is_float(self) -> bool {
        matches!(self, Scalar::F32 | Scalar::F16)
    }
}

/// A component kind and how many of them, 1 to 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Ty {
    pub scalar: Scalar,
    pub width: u8,
}

impl Ty {
    pub const BOOL: Ty = Ty::one(Scalar::Bool);
    pub const U32: Ty = Ty::one(Scalar::U32);
    pub const I32: Ty = Ty::one(Scalar::I32);
    pub const F32: Ty = Ty::one(Scalar::F32);

    pub const fn one(scalar: Scalar) -> Ty {
        Ty { scalar, width: 1 }
    }

    pub const fn of(scalar: Scalar, width: u8) -> Ty {
        Ty { scalar, width }
    }
}

/// An index into [`Clean::values`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Value(pub u32);

impl Value {
    /// The unused places of [`Def::args`].
    pub const NONE: Value = Value(u32::MAX);
}

/// An index into [`Clean::joins`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Join(pub u32);

/// An index into [`Clean::bodies`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Body(pub u32);

/// The name of a loop, for the breaks inside it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Loop(pub u32);

/// One value: an operation on others.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Def {
    pub op: Op,
    pub ty: Ty,
    /// The operands, [`Value::NONE`] past the last. An access has its own list.
    pub args: [Value; 4],
    /// The same in every lane that runs the line.
    pub uniform: bool,
    /// The author wrote `precise`: no pass and no compiler may fuse it with
    /// another operation or change the order it is computed in. Positions that
    /// two programs compute hang on it.
    pub precise: bool,
    /// The offset of the console instruction it comes from, for listings and
    /// refusals only. `u32::MAX`: from none.
    pub place: u32,
}

/// One line. A value is made by the `Let` that names it, once, before every
/// line that reads it; constants and inputs need no line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stmt {
    /// Makes a value: arithmetic, or a memory access with a result.
    Let(Value),
    /// A line for its effect: a store, an atomic whose result is not read, a
    /// barrier.
    Do(Value),
    Set(Join, Value),
    If { when: Value, then: Body, other: Body },
    /// Runs its body until a `Break` of its name, or a `Return`, leaves it.
    Loop { name: Loop, body: Body },
    /// Leaves the loop named, which may be an outer one.
    Break(Loop),
    /// Starts the next turn of the loop named.
    Continue(Loop),
    Return,
    /// Makes a pixel a helper: nothing of it is written, not even memory after
    /// this. The lines after it go on, for its neighbours in the quad.
    Kill,
}

/// A whole program.
#[derive(Debug, Clone, PartialEq)]
pub struct Clean {
    pub stage: Stage,
    /// Empty in a compute program.
    pub interface: Interface,
    /// Lanes in a wave, 32 or 64. Free to change only where no operation looks
    /// at other lanes ([`Clean::looks_across`]).
    pub wave: u8,
    pub float: FloatMode,
    /// Pixels only: some value is read across the quad, so helper lanes run.
    pub helpers: bool,
    /// The operations between lanes count helper lanes too: only where a loop
    /// over the wave gives a value to a quad, and a helper lane has to have its
    /// turn. Without it they are over the live lanes, and what one gives a
    /// helper lane is nobody's value; reads across the quad see it either way.
    pub helpers_count: bool,
    /// The root signature the console program was built for, in slot order.
    pub root: Vec<RootSlot>,
    pub resources: Vec<Resource>,
    /// Bytes of group memory. An access to it is by byte address.
    pub group_bytes: u32,
    pub joins: Vec<Ty>,
    pub values: Vec<Def>,
    pub accesses: Vec<Access>,
    pub bodies: Vec<Vec<Stmt>>,
    pub main: Body,
    /// Joins that only carry control: no source had them. 0 in a program whose
    /// flow nests.
    pub routed: u32,
    /// Compares the source has the other way round, `b > a` for `a < b`: for
    /// the text alone.
    pub turned: std::collections::BTreeSet<Value>,
}

impl Clean {
    pub fn def(&self, v: Value) -> &Def {
        &self.values[v.0 as usize]
    }

    pub fn ty(&self, v: Value) -> Ty {
        self.def(v).ty
    }

    pub fn body(&self, b: Body) -> &[Stmt] {
        &self.bodies[b.0 as usize]
    }

    pub fn access(&self, a: AccessId) -> &Access {
        &self.accesses[a.0 as usize]
    }

    pub fn add(&mut self, def: Def) -> Value {
        self.values.push(def);
        Value(self.values.len() as u32 - 1)
    }

    /// Calls `f` with every value `v` is made from.
    pub fn each_arg(&self, v: Value, mut f: impl FnMut(Value)) {
        let d = self.def(v);
        d.args.iter().copied().filter(|&a| a != Value::NONE).for_each(&mut f);
        if let Op::Access(a) = d.op {
            self.access(a).each_value(f);
        }
    }

    /// The bits of a constant of one component.
    pub fn constant(&self, v: Value) -> Option<u32> {
        match self.def(v).op {
            Op::Constant(bits) => Some(bits),
            _ => None,
        }
    }

    /// Whether some value depends on which lanes share the wave.
    pub fn looks_across(&self) -> bool {
        self.values.iter().any(|d| d.op.lanes() == Some(Lanes::Wave))
    }
}
