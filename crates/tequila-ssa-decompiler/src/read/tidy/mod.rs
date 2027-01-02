//! What makes a clean program just read as near to its source as its lines
//! alone tell: names where they are seen, types, fields.

mod answers;
mod arrays;
mod defaults;
mod division;
mod halves;
mod joins;
mod layout;
mod marks;
mod scopes;
mod signs;
mod slopes;
mod starts;
mod types;

use crate::clean::Clean;
use crate::dead;
use crate::edit::replace;
use crate::pass::{Broken, Pass, settle};
use crate::uniform;

const PASSES: [Pass<()>; 18] = [
    Pass::new("scopes", |p, _| scopes::scopes(p)),
    Pass::new("dead", |p, _| dead::dead(p)),
    Pass::new("answers", |p, _| answers::answers(p)),
    Pass::new("types", |p, _| types::types(p)),
    Pass::new("halves", |p, _| halves::halves(p)),
    Pass::new("signs", |p, _| signs::signs(p)),
    Pass::new("division", |p, _| division::division(p)),
    Pass::new("slopes", |p, _| slopes::slopes(p)),
    Pass::new("starts", |p, _| starts::starts(p)),
    Pass::new("uniform", |p, _| uniform::uniform(p)),
    Pass::new("asked of all lanes", |p, _| uniform::asked(p)),
    Pass::new("at the first lane", |p, _| uniform::at_the_first(p)),
    Pass::new("one name", |p, _| joins::one_name(p)),
    Pass::new("before", |p, _| joins::before(p)),
    Pass::new("defaults", |p, _| defaults::defaults(p)),
    Pass::new("known", |p, _| defaults::known(p)),
    Pass::new("layout", |p, _| layout::layout(p)),
    Pass::new("marks", |p, _| marks::marks(p)),
];

pub(super) fn tidy(p: &mut Clean) -> Result<(), Broken> {
    settle(p, &(), &PASSES)
}
