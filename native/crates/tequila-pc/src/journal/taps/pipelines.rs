//! In which form the programs of a pipeline go to the driver, for the journal.
use super::*;

impl Pipelines {
    /// What is unusual about the code of such a pipeline, for the file. Nothing: it is the engine's own program as the pack has it.
    /// (`LARP_MESH_PACK` and its like decide some of it, so two files can differ here for the same draw.)
    pub(crate) fn forms(&self, of: &Pipeline) -> String {
        let Ok(programs) = Programs::of(&self.shared.pack, of, false) else { return String::new() };
        let Ok((first, pixel)) = programs.code(&self.shared.pack) else { return String::new() };
        let mut forms = Vec::new();
        if of.form != 0 {
            forms.push(format!("form:{}", of.form));
        }
        if first[..] != programs.first.code[..] {
            let packed = self.shared.pack.packed(programs.first.hash, Stage::Mesh).is_some_and(|code| code[..] == first[..]);
            forms.push(if packed { "form:packed" } else { "form:joined" }.to_owned());
        }
        if programs.trims(&first, pixel.as_deref()) {
            forms.push("form:trimmed".to_owned());
        }
        forms.join(" ")
    }
}
