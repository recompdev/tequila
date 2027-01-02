//! What the journal asks of the engine's programs.
use super::*;

impl Program {
    /// [`Pipelines::forms`] of it.
    pub(crate) fn forms(&self, programs: &Programs) -> String {
        programs.pipelines.forms(&self.of)
    }
}
