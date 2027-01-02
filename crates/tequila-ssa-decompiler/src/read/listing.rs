//! The console instructions of a container as lines, to look at and to compare.

use super::{Refused, container, gfx10};

/// One instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub place: usize,
    pub name: &'static str,
    /// As the console's own listing has it, with a number for a label: they
    /// count in the order of the places they stand at.
    pub text: String,
    /// The same with every register that the compiler is free to choose as `R`.
    pub shape: String,
    /// A label stands before it.
    pub label: Option<usize>,
}

/// The code of a container, without what only fills room.
pub fn listing(file: &[u8]) -> Result<Vec<Line>, Refused> {
    let native = container::native(file)?;
    let all = gfx10::decode(&native.code)?;
    let target = |i: &gfx10::Instruction, text: &str| {
        let branch = text.starts_with("s_branch") || text.starts_with("s_cbranch");
        let by = i64::from(i.words[0] as u16 as i16);
        branch.then(|| (i.offset as i64 + 4 + 4 * by) as usize)
    };
    let texts: Vec<String> = all.iter().map(|i| i.text(native.wave64)).collect();
    let mut labels: Vec<usize> = all.iter().zip(&texts).filter_map(|(i, t)| target(i, t)).collect();
    labels.sort_unstable();
    labels.dedup();
    let filler = |t: &str| ["s_nop", "s_code_end", "s_inst_prefetch"].iter().any(|f| t.starts_with(f));
    let mut out: Vec<Line> = Vec::new();
    let mut pending = None;
    for (i, text) in all.iter().zip(texts) {
        pending = labels.binary_search(&i.offset).ok().or(pending);
        if filler(&text) {
            continue;
        }
        let name = i.name().ok_or(Refused::Code { offset: i.offset, reason: "an instruction without a name" })?;
        // Where a branch goes shows in the text; its shape is the branch.
        let (shape, text) = match target(i, &text) {
            Some(t) => (name.into(), format!("{name} L{}", labels.binary_search(&t).unwrap_or(usize::MAX))),
            None => (shape(&text), text),
        };
        out.push(Line { place: i.offset, name, shape, text, label: pending.take() });
    }
    Ok(out)
}

/// Registers and lane masks the compiler hands out become `R`; exec stays.
fn shape(text: &str) -> String {
    let letter = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(letter) {
        out.push_str(&rest[..at]);
        let end = rest[at..].find(|c| !letter(c)).map_or(rest.len(), |n| at + n);
        let word = &rest[at..end];
        rest = &rest[end..];
        let number = word.strip_prefix(['s', 'v']).is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
        if number && word.len() == 1 && rest.starts_with('[') {
            // `s[4:7]`: how many counts, not which.
            let close = rest.find(']').unwrap_or(rest.len() - 1);
            out.push('R');
            rest = &rest[close + 1..];
        } else if number && word.len() > 1 || matches!(word, "vcc" | "vcc_lo" | "vcc_hi") {
            out.push('R');
        } else {
            out.push_str(word);
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::shape;

    #[test]
    fn registers_go_and_the_rest_stays() {
        assert_eq!(shape("v_add_f32 v12, s3, v0"), "v_add_f32 R, R, R");
        assert_eq!(shape("s_and_saveexec_b64 s[4:5], vcc"), "s_and_saveexec_b64 R, R");
        assert_eq!(shape("v_mul_f32 v1, 0x3f000000, v2 clamp"), "v_mul_f32 R, 0x3f000000, R clamp");
        assert_eq!(shape("s_mov_b64 exec, s[2:3]"), "s_mov_b64 exec, R");
    }
}
