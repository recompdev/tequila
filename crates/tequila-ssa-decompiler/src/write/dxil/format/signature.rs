//! The signatures of a program, and what they are in the container: the parts
//! `ISG1`, `OSG1` and `PSG1`, and the lists of the pipeline data.

use super::words;

/// One element, by the numbers of the format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Element {
    pub name: String,
    pub index: u32,
    /// The semantic in DXIL, 0 for a name of the author's own, and in a
    /// signature part.
    pub kind: u8,
    pub system: u32,
    /// The type of a component in DXIL, and in the parts of the container.
    pub component: u8,
    pub part_component: u8,
    pub interpolation: u8,
    /// Row and first column.
    pub place: Option<(u8, u8)>,
    pub width: u8,
    /// The components some line reads or writes, the first one lowest.
    pub used: u8,
}

impl Element {
    fn column(&self) -> u8 {
        self.place.map_or(0, |p| p.1)
    }
}

/// The part of the container that lists `elements`. `minor`: of the shader
/// model; from 6.7 on the part is whole words, and equal names are one.
pub(crate) fn part(elements: &[Element], input: bool, minor: u32) -> Vec<u8> {
    let newer = minor > 6;
    let mut out = Vec::new();
    words(&mut out, &[elements.len() as u32, 8]);
    let mut names = Vec::new();
    let mut at: Vec<u32> = Vec::with_capacity(elements.len());
    for (n, e) in elements.iter().enumerate() {
        let same = |o: &Element| if newer { o.name == e.name } else { e.kind != 0 && o.kind == e.kind };
        at.push(match elements[..n].iter().position(same) {
            Some(first) => at[first],
            None => {
                let start = 8 + 32 * elements.len() + names.len();
                names.extend(e.name.as_bytes());
                names.push(0);
                start as u32
            }
        });
    }
    // By row, those without one last.
    let mut order: Vec<usize> = (0..elements.len()).collect();
    order.sort_by_key(|&n| (elements[n].place.map_or(u32::MAX, |p| p.0.into()), at[n]));
    for n in order {
        let e = &elements[n];
        let row = e.place.map_or(u32::MAX, |p| p.0.into());
        words(&mut out, &[0, at[n], e.index, e.system, e.part_component.into(), row]);
        let used = e.used << e.column();
        // What an input always reads, what an output never writes.
        out.extend([((1 << e.width) - 1) << e.column(), if input { used } else { !used & 15 }, 0, 0]);
        words(&mut out, &[0]);
    }
    out.extend(names);
    if newer {
        out.resize(out.len().next_multiple_of(4), 0);
    }
    out
}

/// Rows a list takes, and the number behind its last component.
pub(crate) fn rows(elements: &[Element]) -> u32 {
    elements.iter().filter_map(|e| e.place).map(|p| u32::from(p.0) + 1).max().unwrap_or(0)
}

pub(crate) fn components(elements: &[Element]) -> u32 {
    let last = |e: &Element| e.place.map(|(row, column)| 4 * u32::from(row) + u32::from(column + e.width));
    elements.iter().filter_map(last).max().unwrap_or(0)
}

/// Which of `outputs` components an input component may reach: all of them.
/// Nothing in D3D12 asks for less. One mask of `width` bits in whole words.
pub(crate) fn reaches(outputs: u32, width: u32) -> impl Iterator<Item = u32> {
    (0..width.div_ceil(32)).map(move |k| {
        let bits = outputs.saturating_sub(32 * k).min(32);
        ((1u64 << bits) - 1) as u32
    })
}

/// The lists of the pipeline data, after its resources: the names, the
/// numbers behind them, the elements of all signatures, and what each input
/// may reach.
pub(super) fn pipeline(out: &mut Vec<u8>, inputs: &[Element], outputs: &[Element], primitives: &[Element]) {
    let mut names = vec![0];
    let mut indexes: Vec<u32> = Vec::new();
    let mut records = Vec::new();
    for e in inputs.iter().chain(outputs).chain(primitives) {
        let mut name = 0;
        if e.kind == 0 {
            let bytes: Vec<u8> = e.name.bytes().chain([0]).collect();
            name = names.windows(bytes.len()).position(|w| w == bytes).unwrap_or_else(|| {
                names.extend(&bytes);
                names.len() - bytes.len()
            });
        }
        let index = indexes.iter().position(|&i| i == e.index).unwrap_or_else(|| {
            indexes.push(e.index);
            indexes.len() - 1
        });
        words(&mut records, &[name as u32, index as u32]);
        const HAS_PLACE: u8 = 0x40;
        let (row, columns) = e.place.map_or((0, e.width), |(row, column)| (row, e.width | column << 4 | HAS_PLACE));
        records.extend([1, row, columns, e.kind, e.part_component, e.interpolation, 0, 0]);
    }
    names.resize(names.len().next_multiple_of(4), 0);
    words(out, &[names.len() as u32]);
    out.extend(names);
    words(out, &[indexes.len() as u32]);
    words(out, &indexes);
    if !records.is_empty() {
        words(out, &[16]);
        out.extend(records);
    }
    let (rows_in, rows_out) = (rows(inputs), rows(outputs));
    if rows_in > 0 && rows_out > 0 {
        for n in 0..4 * rows_in {
            let reached = if n < components(inputs) { components(outputs) } else { 0 };
            for mask in reaches(reached, 4 * rows_out) {
                words(out, &[mask]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(name: &str, kind: u8, place: Option<(u8, u8)>, width: u8) -> Element {
        Element {
            name: name.into(),
            index: 0,
            kind,
            system: 0,
            component: 9,
            part_component: 3,
            interpolation: 2,
            place,
            width,
            used: 1,
        }
    }

    #[test]
    fn a_part_is_in_the_order_of_the_rows() {
        let list = [element("SV_Depth", 17, None, 1), element("B", 0, Some((1, 2)), 2), element("A", 0, Some((0, 0)), 4)];
        let part = part(&list, false, 6);
        let row = |n: usize| u32::from_le_bytes(part[8 + 32 * n + 20..][..4].try_into().unwrap());
        assert_eq!([row(0), row(1), row(2)], [0, 1, u32::MAX]);
        // Columns 2 and 3; only the first of them is written.
        assert_eq!(part[8 + 32 + 24..][..2], [0b1100, 0b1011]);
        assert_eq!((rows(&list), components(&list)), (2, 8));
    }

    #[test]
    fn a_mask_is_of_whole_words() {
        assert_eq!(reaches(40, 64).collect::<Vec<_>>(), [u32::MAX, 0xFF]);
        assert_eq!(reaches(8, 64).collect::<Vec<_>>(), [0xFF, 0]);
    }
}
