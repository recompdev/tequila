//! Pass 6b: the walk of a ray through a ray tracing structure becomes one
//! query again.

mod corner;
mod fold;
mod query;
mod tree;
mod view;
mod walk;

use crate::hash::Map as HashMap;

use super::Refused;
use super::lift::Draft;
use crate::clean::{Resource, Value};

/// What the lines of a walk are made of, before it is read.
#[derive(Debug, Clone, Default)]
pub struct Parts {
    pub tests: Vec<NodeTest>,
    pub raw: HashMap<Value, Raw>,
    pub words: HashMap<Value, Scene>,
    /// Lane masks read as numbers, each with what it asks of a lane.
    pub masks: HashMap<Value, Value>,
}

/// A ray against one node of a structure.
#[derive(Debug, Clone)]
pub struct NodeTest {
    pub place: usize,
    /// Where it stands in the draft.
    pub node: usize,
    /// The node pointer has two words.
    pub wide: bool,
    /// Node pointer, extent, origin, direction, one over the direction.
    pub words: Vec<Value>,
    /// The start of the structure, in units of 256 bytes.
    pub base: [Value; 2],
    pub gives: [Value; 4],
}

/// A word read at an address of two words and a fixed offset.
#[derive(Debug, Clone, Copy)]
pub struct Raw {
    pub low: Value,
    pub high: Value,
    pub at: i32,
    pub place: usize,
}

/// A word of the descriptor of a structure.
#[derive(Debug, Clone)]
pub struct Scene {
    pub resource: Resource,
    pub index: Option<Value>,
    pub word: u8,
}

pub fn rays(d: &mut Draft) -> Result<(), Refused> {
    if d.rays.tests.is_empty() {
        return Ok(());
    }
    let view = view::View::new(d);
    let walks = walk::walks(&view)?;
    let (p, nodes, graph, broken) = query::build(&view, &walks)?;
    (d.p, d.nodes, d.graph, d.broken) = (p, nodes, graph, broken);
    d.rays = Parts::default();
    Ok(())
}
