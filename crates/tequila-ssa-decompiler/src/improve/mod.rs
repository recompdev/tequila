//! Passes from a clean program to a better one. They know nothing else: no
//! console code and no DXIL.

mod again;
mod arms;
mod twins;

use crate::clean::Clean;
use crate::pass::{Broken, Pass, checked, settle};
use crate::engine::Driver;
use crate::savings::{Saving, Savings};

const PASSES: [Pass<Savings>; 3] = [
    Pass::new("again", |p, _| again::again(p)).saves(Saving::Again),
    Pass::new("arms", |p, _| arms::arms(p)).saves(Saving::Arms),
    Pass::new("twins", |p, _| twins::twins(p)).saves(Saving::Twins),
];

/// What the product does with every program, whatever the driver.
pub fn improve(program: &mut Clean) -> Result<(), Broken> {
    improve_with(program, Savings::of(Driver::Other))
}

pub fn improve_with(program: &mut Clean, savings: Savings) -> Result<(), Broken> {
    checked(program, "reading")?;
    settle(program, &savings, &PASSES)
}
