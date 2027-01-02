//! What the game calls its programs for the card (`CS_BatchCullMeshlets_445ed429`: the function that was made into it, and a sum of the file that stood in).
//! It stands in plain text in the container of each, among the texts of the part that describes it to a pipeline (`PSV0`).
use std::collections::HashMap;
use std::sync::{LazyLock, PoisonError, RwLock};

/// By the sums of the programs, as the rest of Tequila knows them.
static NAMES: RwLock<Option<HashMap<u64, Box<str>>>> = RwLock::new(None);
/// What the game's own tools put behind each.
const END: &[u8] = b"_Wrapped";

/// The name in a container.
fn name(container: &[u8]) -> Option<&str> {
    let word = |at: usize| Some(u32::from_le_bytes(container.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
    if !container.starts_with(b"DXBC") {
        return None;
    }
    let parts = (0..word(28)?.min(64)).filter_map(|i| word(32 + 4 * i));
    let part = parts.into_iter().find(|&at| container.get(at..).is_some_and(|part| part.starts_with(b"PSV0")))?;
    let texts = container.get(part + 8..(part + 8).checked_add(word(part + 4)?)?)?;
    let end = texts.windows(END.len()).rposition(|w| w == END)?;
    let from = texts[..end].iter().rposition(|&b| !(b.is_ascii_alphanumeric() || b == b'_')).map_or(0, |at| at + 1);
    std::str::from_utf8(&texts[from..end]).ok().filter(|name| !name.is_empty())
}

/// The engine makes a pipeline with this program.
pub(super) fn met(program: u64, container: &[u8]) {
    static ASKED: LazyLock<bool> = LazyLock::new(super::asks_what_parts_cost);
    if !*ASKED || NAMES.read().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|all| all.contains_key(&program)) {
        return;
    }
    if let Some(name) = name(container) {
        NAMES.write().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().insert(program, name.into());
    }
}

/// `said`, and behind it the names of those of these programs that have one.
pub(super) fn with_names(said: String, programs: impl IntoIterator<Item = u64>) -> String {
    let names = NAMES.read().unwrap_or_else(PoisonError::into_inner);
    programs.into_iter().filter_map(|program| names.as_ref()?.get(&program)).fold(said, |said, name| said + " " + name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(texts: &[u8]) -> Vec<u8> {
        let mut all = b"DXBC".to_vec();
        all.resize(28, 0);
        let word = |n: usize| (n as u32).to_le_bytes();
        // (Two parts: another first, whose own text is none of ours.)
        let other = b"CS_No_00000000_Wrapped";
        [word(2), word(40), word(48 + other.len())].iter().for_each(|w| all.extend(w));
        all.extend(b"DXIL");
        all.extend(word(other.len()));
        all.extend(other);
        all.extend(b"PSV0");
        all.extend(word(texts.len()));
        all.extend(texts);
        all
    }

    #[test]
    fn a_name_stands_among_the_texts_of_its_part() {
        let whole = container(b"\x07\0\0\0POSITION\0CS_Tree_BatchCull_c47eb2b0_Wrapped\0\0");
        assert_eq!(name(&whole), Some("CS_Tree_BatchCull_c47eb2b0"));
        assert_eq!(name(&container(b"POSITION\0main\0")), None);
        assert_eq!([name(&whole[..whole.len() - 8]), name(b"DXBC"), name(b"")], [None; 3]);
    }

    #[test]
    fn a_program_without_a_name_is_told_by_its_number() {
        NAMES.write().unwrap().get_or_insert_default().insert(0xABCD_EF01, "PS_Sky_00000001".into());
        assert_eq!(with_names("vs=1 ps=2".into(), [0xABCD_EF00, 0xABCD_EF01]), "vs=1 ps=2 PS_Sky_00000001");
    }
}
