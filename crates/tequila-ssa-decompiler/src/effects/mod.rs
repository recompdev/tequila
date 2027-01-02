//! Screen effects a player may leave out: the vignette, the dark gradient at
//! the screen's edges, depth of field and heat haze. The title has no setting
//! for them.
//!
//! Each is found by what it is in the clean program (the words of the constant
//! buffer it is drawn from, and what they are combined with) and left out the
//! way the program itself draws nothing of it. What is not found whole is not
//! touched, and the answer says so.

mod depth_of_field;
mod gradient;
mod heat_haze;
mod names;
#[cfg(test)]
mod tests;
mod vignette;

pub use names::{MAX_CONTAINER, drawn_by};

use crate::clean::{Body, Clean, Stmt, Value};
use crate::dead::dead;

/// Some of the effects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Effects {
    pub vignette: bool,
    /// Three colours down the screen times three across it: the dark edges.
    pub gradient: bool,
    pub depth_of_field: bool,
    pub heat_haze: bool,
}

impl Effects {
    pub const NONE: Effects = Effects { vignette: false, gradient: false, depth_of_field: false, heat_haze: false };
    pub const ALL: Effects = Effects { vignette: true, gradient: true, depth_of_field: true, heat_haze: true };

    pub fn any(self) -> bool {
        self != Effects::NONE
    }

    /// The same bits for ever: hosts keep them on disk and in keys.
    pub fn bits(self) -> u8 {
        let all = [self.vignette, self.gradient, self.depth_of_field, self.heat_haze];
        all.iter().enumerate().map(|(n, &on)| u8::from(on) << n).sum()
    }

    pub fn from_bits(bits: u8) -> Effects {
        let on = |n: u8| bits >> n & 1 != 0;
        Effects { vignette: on(0), gradient: on(1), depth_of_field: on(2), heat_haze: on(3) }
    }

    /// Those that `other` has not.
    pub fn without(self, other: Effects) -> Effects {
        Effects::from_bits(self.bits() & !other.bits())
    }
}

/// Leaves `asked` out of `p`; those that were found. What the others are drawn
/// with stays as it is.
pub fn leave_out(p: &mut Clean, asked: Effects) -> Effects {
    let found = Effects {
        vignette: asked.vignette && vignette::leave_out(p),
        gradient: asked.gradient && gradient::leave_out(p),
        depth_of_field: asked.depth_of_field && depth_of_field::leave_out(p),
        heat_haze: asked.heat_haze && heat_haze::leave_out(p),
    };
    while found.any() && dead(p) {}
    found
}

/// Goes one way at line `line` of `body`, an `if`, for ever.
fn always(p: &mut Clean, body: Body, line: usize, way: Body) {
    let inside = std::mem::take(&mut p.bodies[way.0 as usize]);
    let body = &mut p.bodies[body.0 as usize];
    debug_assert!(matches!(body[line], Stmt::If { .. }));
    // Nothing is reached behind a line that leaves.
    let leaves = matches!(inside.last(), Some(Stmt::Break(_) | Stmt::Continue(_) | Stmt::Return));
    let end = if leaves { body.len() } else { line + 1 };
    body.splice(line..end, inside);
}

/// Every `if`: its body and line there, and what it is.
fn ifs(p: &Clean) -> impl Iterator<Item = (Body, usize, [Body; 2], Value)> + '_ {
    p.bodies.iter().enumerate().flat_map(|(b, lines)| {
        lines.iter().enumerate().filter_map(move |(n, s)| match *s {
            Stmt::If { when, then, other } => Some((Body(b as u32), n, [then, other], when)),
            _ => None,
        })
    })
}
