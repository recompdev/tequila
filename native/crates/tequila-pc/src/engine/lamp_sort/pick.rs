//! Which width this processor is fastest with. Wider is not faster everywhere: some take a gather apart into single loads, or 512 bits into two
//! halves. So each puts the same made-up lamps in order a few times at the start, which takes less than a millisecond. One that came to another
//! order than one lamp at a time does would be left out. Adapted from EngineHook (GPL-3.0-or-later, `lamps/choose.rs`).
use std::hint::black_box;
use std::time::Instant;

use super::keys::{self, Form, LAMP, Lamps, View};
use super::{Row, sorted};

/// As many as a street at night has.
const STREET: usize = 128;
const ROUNDS: usize = 16;
/// Once alone is too short for the clock.
const TIMES: u32 = 4;

pub(super) struct Street {
    lamps: Vec<[u32; LAMP / 4]>,
    rows: Vec<Row>,
}

impl Street {
    pub(super) fn new(count: usize) -> Self {
        let lamp = |n: usize| {
            let mut lamp = [0u32; LAMP / 4];
            // (Here and there, as the lamps of a table that is filled and emptied are.)
            let place = (n * 37 % 101) as f32;
            for (at, number) in [(0, place), (4, 3.0), (8, 5.0 - place / 8.0), (keys::REACHES, 8.0), (keys::WIDE, 2.0), (keys::LARGER, 1.25)] {
                lamp[at / 4] = number.to_bits();
            }
            lamp[keys::KIND / 4] = [1, 2, keys::TUBE][n % 3];
            lamp
        };
        let row = |n: usize| Row([(n * 29 % count) as u32, n as u32, 0, 0, 0, 0, 0, 0]);
        Self { lamps: (0..count).map(lamp).collect(), rows: (0..count).map(row).collect() }
    }

    /// The rows in order, and where the farthest light ends.
    pub(super) fn sorted(&self, form: Form) -> Option<(Vec<Row>, u32)> {
        let mut rows = self.rows.clone();
        let mut farthest = 1.0f32;
        let view = View { along: [0.8, 0.6, -0.1, 0.0], from: [20.0, -4.0, 1.5, 1.0], farthest: &raw mut farthest };
        // SAFETY: each row names one of the lamps here, and the caller names a form of `forms`.
        let done = unsafe { sorted(form, Lamps(self.lamps.as_ptr().cast()), &mut rows, self.rows.len() as isize, &view) };
        // SAFETY: the number above, by the pointer it was written through.
        done.then(|| (rows, unsafe { view.farthest.read() }.to_bits()))
    }
}

/// The fastest of `forms`, which this processor has, and the time of each in nanoseconds.
pub(super) fn fastest(forms: &[Form]) -> (Form, Vec<(Form, u64)>) {
    let street = Street::new(STREET);
    let right = street.sorted(Form::One);
    let mut times: Vec<(Form, u64)> = forms.iter().filter(|&&form| street.sorted(form) == right).map(|&form| (form, u64::MAX)).collect();
    for _ in 0..ROUNDS {
        for (form, least) in &mut times {
            let begun = Instant::now();
            for _ in 0..TIMES {
                black_box(black_box(&street).sorted(*form));
            }
            *least = (*least).min((begun.elapsed() / TIMES).as_nanos() as u64);
        }
    }
    let best = times.iter().min_by_key(|(_, time)| *time).map_or(Form::One, |(form, _)| *form);
    (best, times)
}

pub(super) fn in_words(times: &[(Form, u64)]) -> String {
    let each: Vec<String> = times.iter().map(|(form, time)| format!("{form:?} {time} ns")).collect();
    format!("{STREET} lamps: {}", each.join(", "))
}
