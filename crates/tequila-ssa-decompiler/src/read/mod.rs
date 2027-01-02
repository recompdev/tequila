//! Console code to a clean program, one pass after another. Each pass leaves a
//! form the next can rely on; none repairs an earlier one.

mod arrays;
mod barriers;
pub mod blocks;
pub mod conditions;
pub mod container;
pub mod flow;
mod gather;
pub mod gfx10;
mod heads;
pub mod lanes;
pub mod lift;
pub mod listing;
mod mesh;
mod ordered;
#[cfg(test)]
mod ordered_tests;
pub mod rays;
pub mod registers;
mod samplers;
pub mod spills;
pub mod stages;
pub mod structure;
pub mod tails;
mod tidy;
pub mod values;
pub mod waterfall;
pub mod waves;

use crate::clean::{Clean, check};

/// The clean program in the bytes of a container.
pub fn program(container: &[u8]) -> Result<Clean, Refused> {
    clean(&container::native(container)?)
}

/// Every reason why a container is not read, and not the first alone: each once,
/// in the order of the code. Behind an instruction that is not known, only the
/// others of that kind are named; a program whose flow or masks are not
/// understood has that one only. None of it where the program is read.
pub fn causes(container: &[u8]) -> Vec<Refused> {
    let all = || {
        let native = container::native(container)?;
        let unknown = blocks::unknown(&native.code, native.wave64);
        if !unknown.is_empty() {
            return Ok(unknown);
        }
        let (draft, mut found) = draft(&native, true)?;
        if found.is_empty() {
            clean(&native)?;
        } else {
            // Of what comes behind, only this does not ask for a value that is missing.
            let whole = structure::structure(&draft).and_then(|mut p| stages::turns_seen::helpers_take_turns(&mut p, || stages::narrow::asks(&native.code, native.wave64)));
            found.extend(whole.err());
        }
        Ok(found)
    };
    let mut found = all().unwrap_or_else(|why| vec![why]);
    lift::causes::once_each(&mut found);
    found
}

/// The clean program of what a container says.
pub fn clean(native: &container::Native) -> Result<Clean, Refused> {
    let (draft, _) = draft(native, false)?;
    let mut p = structure::structure(&draft)?;
    if let stages::Record::Mesh(_) = &native.stage {
        mesh::ending(&mut p)?;
    }
    tidy::tidy(&mut p).map_err(|f| Refused::Broken(f.to_string()))?;
    stages::turns_seen::helpers_take_turns(&mut p, || stages::narrow::asks(&native.code, native.wave64))?;
    // In every build: a program that breaks its rules has a value on no way to
    // where it is read, and no writer tells it from a right one.
    check::check(&p).map_err(|broken| Refused::Broken(format!("what was read: {broken}")))?;
    Ok(p)
}

/// The lines as values, in the blocks of the console code; with `go_on` also
/// the reasons why it is not the program.
fn draft(native: &container::Native, go_on: bool) -> Result<(lift::Draft, Vec<Refused>), Refused> {
    let group: u32 = native.threads.iter().product();
    let one_wave = native.stage == stages::Record::Compute && group <= if native.wave64 { 64 } else { 32 };
    let mut blocks = blocks::blocks_of(&native.code, native.wave64, one_wave)?;
    heads::asked_once(&mut blocks);
    spills::unspill(&mut blocks)?;
    if let stages::Record::Pixel(p) = &native.stage {
        stages::live::drop_live_mask(&mut blocks, native.wave64, p.kills)?;
    }
    waves::fold(&mut blocks, native.wave64);
    waterfall::flatten(&mut blocks);
    arrays::extents(&mut blocks, numbered)?;
    let mut graph = numbered(&blocks)?;
    while tails::apart(&mut blocks, &graph) {
        graph = numbered(&blocks)?;
    }
    let mut lanes = lanes::lanes(&graph, &blocks, native.wave64)?;
    let flow = flow::flow(&blocks, &graph, &mut lanes)?;
    let (mut draft, found) = lift::lift(native, &blocks, flow, &mut lanes, go_on)?;
    if found.is_empty() {
        rays::rays(&mut draft)?;
        draft.left_behind_walks();
        draft.refuse_read()?;
    }
    Ok((draft, found))
}

fn numbered(blocks: &[blocks::Block]) -> Result<values::Graph, Refused> {
    let line = |i: &blocks::Inst| {
        let line = values::Line::new(i.touched.reads.iter().copied(), i.touched.writes.iter().copied());
        values::Line { copies: i.is_copy(), ..line }
    };
    let lines = blocks.iter().map(|b| b.insts.iter().map(line).collect()).collect();
    values::Graph::new(lines, blocks.iter().map(|b| b.exit.targets()).collect())
}

/// Why a program is not read. Every stop has a name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("container: {0}")]
    Container(&'static str),
    #[error("console code at {offset:#x}: {reason}")]
    Code { offset: usize, reason: &'static str },
    #[error("{what}, at {offset:#x}")]
    NotYet { offset: usize, what: String },
    /// A fault of the reader, not of the program.
    #[error("{0}")]
    Broken(String),
}

impl Refused {
    pub fn not_yet(offset: usize, what: impl Into<String>) -> Self {
        Refused::NotYet { offset, what: what.into() }
    }

    /// The name alone, to count refusals by.
    pub fn name(&self) -> String {
        match self {
            Refused::Container(what) => format!("container: {what}"),
            Refused::Code { reason, .. } => format!("console code: {reason}"),
            Refused::NotYet { what, .. } => what.clone(),
            Refused::Broken(what) => what.split(" (value").next().unwrap_or(what).to_string(),
        }
    }
}
