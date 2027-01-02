//! Programs for the card.
use std::time::Duration;

use tequila_journal::kinds::Programs;
use tequila_journal::{UNKNOWN, note, wants};

use crate::render::figures;

/// For the file: where a program came from.
pub(super) const SOURCES: [&str; 3] = ["from disk", "compiled", "refused"];

/// The numbers of the programs in their name ("mesh 12c1f0c692c4bd3a with pixel ca34c264c930ef2f"), as the log and `render.pack` have them.
fn numbers(name: &str) -> [u64; 2] {
    let mut all = name.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| word.len() == 16).filter_map(|word| u64::from_str_radix(word, 16).ok());
    std::array::from_fn(|_| all.next().unwrap_or(UNKNOWN))
}

/// See [`super::program_waited`].
pub(super) fn waited(name: &str, source: usize, took: Duration, at_work: f64) {
    let [first, second] = numbers(name);
    note!(ProgramWait { first, second, source: source as u64, took: took.as_nanos() as u64, at_work });
}

pub(super) fn sample() {
    let Some(renderer) = figures::renderer().filter(|_| wants::<Programs>()) else { return };
    let stats = renderer.programs.pipelines.stats();
    note!(Programs {
        compiled: stats.made.saturating_sub(stats.from_disk),
        from_disk: stats.from_disk,
        waiting: stats.waiting,
        failed: stats.failed,
        time: (stats.milliseconds * 1e6) as u64,
        left_out: figures::counted().late,
    });
}

#[test]
fn a_programs_numbers_are_in_its_name() {
    assert_eq!(numbers("mesh 12c1f0c692c4bd3a with pixel ca34c264c930ef2f"), [0x12c1_f0c6_92c4_bd3a, 0xca34_c264_c930_ef2f]);
    assert_eq!(numbers("compute 12c1f0c692c4bd3a"), [0x12c1_f0c6_92c4_bd3a, UNKNOWN]);
}
