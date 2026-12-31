//! The whole panel, as Darner's F3 draws it (its `overlay/dstats.rs`): a slim dark box with a bar from pink to cyan along its top, names on the left
//! and numbers on the right, lines between the parts, then the graphs, and bars split into what they are made of, the largest first, each part named
//! on a line of its own below.
use std::sync::Arc;

use super::super::Pane;
use super::super::page::Colour;
use super::draw::{Face, Sheet, border, layout_scale, s, shadow, text_px, theme};

pub(super) const GRAPHS: usize = 4;
/// Samples across a graph, the newest on the right.
pub(super) const HISTORY: usize = 240;
const GRAPH_LOOKS: [(&str, Colour); GRAPHS] = [("FPS/60", theme::CYAN), ("CPU", theme::PINK), ("RAM", theme::AMBER), ("VRAM", theme::MINT)];
/// The ground of a bar beyond its mark.
const OVER_BG: Colour = [64, 22, 40];
const WIDTH: u32 = 264;
/// The short name of the small parts together.
pub(super) const OTHER: &str = "OTH";

/// A part of a bar: its short name and its whole one, how much it is, and its colour.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Piece {
    pub(super) short: &'static str,
    pub(super) name: &'static str,
    pub(super) amount: u64,
    pub(super) colour: Colour,
}

/// The largest first; those below `least` together at the end.
pub(super) fn largest_first(all: &[Piece], least: u64) -> Vec<Piece> {
    let (mut out, small): (Vec<_>, Vec<_>) = all.iter().cloned().partition(|p| p.amount >= least);
    out.sort_by_key(|p| std::cmp::Reverse(p.amount));
    let amount = small.iter().map(|p| p.amount).sum();
    if amount > 0 {
        out.push(Piece { short: OTHER, name: "", amount, colour: theme::MUTED });
    }
    out
}

/// Where the parts of a bar lie: a texel each at least, and none beyond the end.
fn spans(pieces: &[Piece], whole: u64, from: u32, to: u32) -> Vec<(u32, u32)> {
    let (across, whole, mut at) = (u64::from(to.saturating_sub(from)), whole.max(1), from);
    let mut span = |p: &Piece| {
        let end = (at + ((p.amount * across + whole / 2) / whole).max(1) as u32).min(to);
        (at < end).then(|| (std::mem::replace(&mut at, end), end))
    };
    pieces.iter().map_while(&mut span).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    /// A name and its number; `small`: what matters less.
    Metric { label: &'static str, value: String, colour: Colour, bold: bool, small: bool },
    Line(String),
    Divider,
    /// Parts side by side over `whole`, with a line at `mark`; `over`: what lies beyond that is too much.
    Bar { name: &'static str, pieces: Vec<Piece>, whole: u64, mark: u64, over: bool },
}

pub(super) fn metric(label: &'static str, value: String, colour: Colour) -> Row {
    Row::Metric { label, value, colour, bold: false, small: false }
}

pub(super) fn strong(label: &'static str, value: String, colour: Colour) -> Row {
    Row::Metric { label, value, colour, bold: true, small: false }
}

pub(super) fn small(label: &'static str, value: String, colour: Colour) -> Row {
    Row::Metric { label, value, colour, bold: false, small: true }
}

/// All that is on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Stats {
    pub(super) rows: Vec<Row>,
    /// The samples of each graph, the oldest first, 0 to 1.
    pub(super) graphs: Option<[Vec<f32>; GRAPHS]>,
    pub(super) below: Vec<Row>,
}

/// Its measures at a scale, in texels.
struct Measures {
    pct: u32,
    pad: u32,
    top: u32,
    bottom: u32,
    step: u32,
    small_step: u32,
    /// The room of a line between two parts, and how far down in it the line is.
    divider: u32,
    divider_at: u32,
    graph: u32,
    gap: u32,
}

impl Measures {
    fn of(pct: u32) -> Measures {
        let of = |base| s(base, layout_scale(pct));
        Measures { pct, pad: of(10), top: of(3) + of(7), bottom: of(7), step: of(15), small_step: of(13), divider: of(7), divider_at: of(2), graph: of(14), gap: of(4) }
    }

    fn step(&self, row: &Row) -> u32 {
        match row {
            Row::Metric { small: false, .. } => self.step,
            Row::Metric { .. } | Row::Line(_) => self.small_step,
            Row::Divider => self.divider,
            Row::Bar { .. } => self.graph + self.gap,
        }
    }
}

/// Its size at a scale.
fn size(of: &Stats, pct: u32) -> [u32; 2] {
    let m = Measures::of(pct);
    let rows = |rows: &[Row]| rows.iter().map(|r| m.step(r)).sum::<u32>();
    let more = of.graphs.is_some() || !of.below.is_empty();
    let line = if more && !of.rows.is_empty() { m.divider } else { 0 };
    let graphs = if of.graphs.is_some() { GRAPHS as u32 * (m.graph + m.gap) - if of.below.is_empty() { m.gap } else { 0 } } else { 0 };
    [s(WIDTH, layout_scale(pct)), m.top + rows(&of.rows) + line + graphs + rows(&of.below) + m.bottom]
}

/// The scale and what of the panel there is room for: one the player wants larger than usual (`usual`, `wanted`: percent) is made smaller until it
/// fits, down to the usual one. After that what is lowest goes first: the rows below the graphs, the graphs, the rows.
pub(super) fn fit(of: &mut Stats, usual: u32, wanted: u32, room: [u32; 2]) -> u32 {
    let fits = |of: &Stats, pct| size(of, pct).iter().zip(room).all(|(&n, room)| n <= room);
    let mut pct = wanted;
    while pct > usual && !fits(of, pct) {
        pct = (pct - pct / 20).max(usual);
    }
    while size(of, pct)[1] > room[1] {
        if of.below.pop().is_some() || of.graphs.take().is_some() {
            continue;
        }
        if of.rows.pop().is_none() {
            break;
        }
        while of.rows.last() == Some(&Row::Divider) {
            of.rows.pop();
        }
    }
    pct
}

/// It as texels; `ground`: how much its ground covers.
pub(super) fn paint(of: &Stats, pct: u32, ground: f32) -> Result<([u32; 2], Vec<u32>), String> {
    let size = size(of, pct);
    let (m, w, line) = (Measures::of(pct), size[0], border(pct));
    let mut c = Sheet::new(size)?;
    c.ground(line, s(3, layout_scale(pct)));
    let mut y = m.top;
    for row in &of.rows {
        draw(&mut c, row, y, &m);
        y += m.step(row);
    }
    if (of.graphs.is_some() || !of.below.is_empty()) && !of.rows.is_empty() {
        draw(&mut c, &Row::Divider, y, &m);
        y += m.divider;
    }
    let (x0, x1) = (m.pad, w - m.pad);
    for (samples, look) in of.graphs.iter().flatten().zip(GRAPH_LOOKS) {
        graph(&mut c, samples, look, y, &m, |c, high, colour| (0..x1 - x0).for_each(|dx| c.fill([x0 + dx, y + m.graph - high(dx)], [x0 + dx + 1, y + m.graph], colour)));
        y += m.graph + m.gap;
    }
    for row in &of.below {
        draw(&mut c, row, y, &m);
        y += m.step(row);
    }
    let texels = c.texels(ground);
    Ok((size, texels))
}

/// A graph with its name; `columns` draws them, each as high as it is told.
fn graph(c: &mut Sheet, samples: &[f32], (name, colour): (&str, Colour), y: u32, m: &Measures, columns: impl FnOnce(&mut Sheet, &dyn Fn(u32) -> u32, Colour)) {
    let (line, x0, x1) = (border(m.pct), m.pad, c.size[0] - m.pad);
    c.fill([x0, y], [x1, y + m.graph], theme::GRAPH_BG);
    let high = |dx: u32| {
        // (All of the history across it, however wide it is.)
        let back = (x1 - x0 - 1 - dx) as usize * HISTORY / (x1 - x0) as usize;
        let value = samples.len().checked_sub(1 + back).and_then(|k| samples.get(k));
        value.map_or(0, |value| (value.clamp(0.0, 1.0) * m.graph as f32).round() as u32)
    };
    columns(c, &high, colour);
    // (On a patch of the ground: what is under it is bright.)
    let face = Face(text_px(9, m.pct), true);
    let patch = c.width(name, face).max(0) as u32 + 2 * line + 2;
    c.fill([x0, y], [(x0 + patch).min(x1), y + (face.0 + 2 * line).min(m.graph)], theme::GRAPH_BG);
    c.text([x0 as i32 + 2, y as i32], name, face, theme::TEXT, 0, false);
}

/// Paints the panel out of the last one, for most of its rows say what they said half a second ago: such a row is copied from there, wherever it lies
/// now, and only the others are drawn, one by one on a small sheet that stays, with its letters. (EngineHook's panel keeps its ink and its picture's
/// memory in the same way: `enginehook-d3d12`'s `overlay/panel/canvas.rs`, GPL-3.0-or-later.) The texels are those of [`paint`], every one of them.
#[derive(Default)]
pub(super) struct Painter {
    desk: Option<Desk>,
    /// The last panel's rows, and at which of its texels each begins; and that panel, once it is laid.
    rows: Vec<(Row, usize)>,
    last: Option<Arc<Pane>>,
}

/// What stays the same for a scale and a ground.
struct Desk {
    pct: u32,
    ground: f32,
    sheet: Sheet,
    /// The panel above its first row, and below its last one.
    top: Vec<u32>,
    bottom: Vec<u32>,
    /// Letters reach from one row into another here: what a row looks like is not its own affair, and the panel is painted as a whole.
    mixed: bool,
}

impl Desk {
    /// Room above a row on the sheet, to see that nothing is there.
    const ABOVE: u32 = 4;

    fn new(m: &Measures, wide: u32, ground: f32) -> Option<Desk> {
        let line = border(m.pct);
        let high = (Self::ABOVE + m.step.max(m.graph + m.gap) + m.step).max(m.top + m.bottom + 2 * line);
        let mut sheet = Sheet::new([wide, high]).ok()?;
        sheet.ground(line, s(3, layout_scale(m.pct)));
        let mut top = sheet.texels(ground);
        let bottom = top.split_off(((high - m.bottom) * wide) as usize);
        top.truncate((m.top * wide) as usize);
        Some(Desk { pct: m.pct, ground, sheet, top, bottom, mixed: false })
    }

    /// Adds what `draw` makes from a row of the sheet on, and is so high, to the texels.
    fn add(&mut self, high: u32, out: &mut Vec<u32>, draw: impl FnOnce(&mut Sheet, u32)) {
        let line = border(self.pct);
        self.sheet.blank(line);
        draw(&mut self.sheet, Self::ABOVE);
        self.mixed |= !self.sheet.strip(Self::ABOVE, high, line, self.ground, out);
    }
}

impl Painter {
    /// None: it is [`paint`]'s.
    pub(super) fn paint(&mut self, of: &Stats, pct: u32, ground: f32) -> Option<([u32; 2], Vec<u32>)> {
        let (size, m, last) = (size(of, pct), Measures::of(pct), self.last.take());
        let mut before = std::mem::take(&mut self.rows);
        if self.desk.as_ref().is_none_or(|d| (d.pct, d.ground) != (pct, ground)) {
            self.desk = Desk::new(&m, size[0], ground);
            before.clear();
        }
        let desk = self.desk.as_mut().filter(|d| !d.mixed)?;
        let wide = size[0] as usize;
        let mut texels = Vec::with_capacity(wide * size[1] as usize);
        texels.extend_from_slice(&desk.top);
        let mut rows: Vec<(Row, usize)> = Vec::with_capacity(before.len());
        let mut add = |desk: &mut Desk, texels: &mut Vec<u32>, row: &Row| {
            let (at, high) = (texels.len(), m.step(row));
            // (Most are where they were.)
            let there = before.get(rows.len()).filter(|b| b.0 == *row).or_else(|| before.iter().find(|b| b.0 == *row));
            match there.and_then(|&(_, from)| last.as_ref()?.texels.get(from..from + high as usize * wide)) {
                Some(same) => texels.extend_from_slice(same),
                None => desk.add(high, texels, |c, y| draw(c, row, y, &m)),
            }
            rows.push((row.clone(), at));
        };
        let line = ((of.graphs.is_some() || !of.below.is_empty()) && !of.rows.is_empty()).then_some(&Row::Divider);
        of.rows.iter().chain(line).for_each(|row| add(desk, &mut texels, row));
        for (i, (samples, look)) in of.graphs.iter().flatten().zip(GRAPH_LOOKS).enumerate() {
            let gap = if i + 1 == GRAPHS && of.below.is_empty() { 0 } else { m.gap };
            desk.add(m.graph + gap, &mut texels, |c, y| {
                graph(c, samples, look, y, &m, |c, high, colour| c.columns([m.pad, size[0] - m.pad], y + m.graph, colour, high));
            });
        }
        of.below.iter().for_each(|row| add(desk, &mut texels, row));
        texels.extend_from_slice(&desk.bottom);
        self.rows = rows;
        (!desk.mixed && texels.len() == wide * size[1] as usize).then_some((size, texels))
    }

    /// This is the panel that was painted last.
    pub(super) fn laid(&mut self, pane: &Arc<Pane>) {
        self.last = Some(pane.clone());
    }
}

fn draw(c: &mut Sheet, row: &Row, y: u32, m: &Measures) {
    let (line, shade, x0, x1) = (border(m.pct), shadow(m.pct), m.pad, c.size[0] - m.pad);
    let (left, right, top) = (x0 as i32, x1 as i32, y as i32);
    match row {
        Row::Metric { label, value, colour, bold, small } => {
            let px = text_px(if *small { 10 } else { 12 }, m.pct);
            let (plain, face) = (Face(px, false), Face(px, *bold));
            let label = c.fitted(label, plain, (right - left) * 2 / 3);
            c.text([left, top], label, plain, if *small { theme::MUTED } else { theme::LABEL }, shade, false);
            let room = right - left - c.width(label, plain) - c.width(" ", plain);
            let value = c.fitted(value, face, room);
            c.text([right, top], value, face, *colour, shade, true);
        }
        Row::Line(text) => {
            let face = Face(text_px(10, m.pct), false);
            let text = c.fitted(text, face, right - left);
            c.text([left, top], text, face, theme::MUTED, shade, false);
        }
        Row::Divider => c.fill([x0, y + m.divider_at], [x1, y + m.divider_at + line], theme::DIVIDER),
        Row::Bar { name, pieces, whole, mark, over } => {
            let whole = (*whole).max(1);
            let low = y + m.graph;
            let at_mark = x0 + (mark.min(&whole) * u64::from(x1 - x0) / whole) as u32;
            c.fill([x0, y], [x1, low], theme::GRAPH_BG);
            if *over {
                c.fill([at_mark, y], [x1, low], OVER_BG);
            }
            let face = Face(text_px(9, m.pct), true);
            for (piece, (at, end)) in pieces.iter().zip(spans(pieces, whole, x0, x1)) {
                // (A line of the ground between two of them.)
                let end = if end - at > 2 { end - line } else { end };
                c.fill([at, y], [end, low], piece.colour);
                if c.width(piece.short, face) + 2 <= (end.saturating_sub(at)) as i32 {
                    c.text([at as i32 + 2, top], piece.short, face, theme::BG, 0, false);
                }
            }
            if *mark > 0 && (*over || *mark < whole) {
                c.fill([at_mark, y], [(at_mark + line).min(x1), low], theme::TEXT);
            }
            // (Its name is a warning if its parts are more than it is long.)
            let cut = pieces.iter().map(|p| p.amount).sum::<u64>() > whole;
            let patch = c.width(name, face).max(0) as u32 + 2 * line + 2;
            c.fill([x1.saturating_sub(patch).max(x0), y], [x1, y + (face.0 + 2 * line).min(m.graph)], theme::GRAPH_BG);
            c.text([right - 2, top], name, face, if cut { theme::CORAL } else { theme::TEXT }, 0, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn piece(short: &'static str, amount: u64) -> Piece {
        Piece { short, name: short, amount, colour: theme::CYAN }
    }

    #[test]
    fn a_bar_has_its_largest_part_first_and_the_small_ones_together() {
        let out = largest_first(&[piece("A", 600), piece("B", 9000), piece("C", 100), piece("D", 200)], 500);
        assert_eq!(out.iter().map(|p| (p.short, p.amount)).collect::<Vec<_>>(), [("B", 9000), ("A", 600), (OTHER, 300)]);
        let parts = [piece("A", 30), piece("B", 20)];
        assert_eq!(spans(&parts, 100, 10, 110), [(10, 40), (40, 60)]);
        assert_eq!(spans(&parts, 40, 0, 40).last(), Some(&(30, 40)), "none goes beyond the end");
    }

    #[test]
    fn letters_that_reach_into_another_row_are_seen() {
        let of = Stats { rows: vec![metric("FPS", "60".into(), theme::TEXT)], ..Stats::default() };
        for (by, mixed) in [(0, false), (-3, true), (4, true)] {
            let mut painter = Painter::default();
            assert!(painter.paint(&of, 117, 1.0).is_some());
            let desk = painter.desk.as_mut().unwrap();
            // (As high as its letters without the room that a row leaves around them.)
            desk.add(text_px(12, 117), &mut Vec::new(), |c, y| c.fill([20, y.saturating_add_signed(by)], [30, y.saturating_add_signed(by) + 14], theme::TEXT));
            assert_eq!((desk.mixed, painter.paint(&of, 117, 1.0).is_none()), (mixed, mixed), "{by}");
            // Another scale has a sheet of its own.
            assert!(painter.paint(&of, 156, 1.0).is_some());
        }
    }

    #[test]
    fn what_there_is_no_room_for_goes_from_below() {
        let row = || metric("FPS", "60".into(), theme::TEXT);
        let all = Stats { rows: vec![row(); 10], graphs: Some(Default::default()), below: vec![Row::Line("a part".into()); 5] };
        // As large as is wanted if there is room; else smaller, but not smaller than usual.
        let mut of = all.clone();
        assert_eq!((fit(&mut of, 100, 200, [2000, 2000]), &of), (200, &all));
        let pct = fit(&mut of, 100, 200, [2000, size(&all, 150)[1]]);
        assert!((130..=150).contains(&pct) && of == all, "{pct}");
        assert_eq!(fit(&mut of, 100, 200, [2000, size(&all, 100)[1] - 1]), 100);
        assert_eq!((of.rows.len(), of.graphs.is_some(), of.below.len()), (10, true, 4));
        let mut long = Stats { rows: vec![row(), Row::Divider, row()], ..all };
        fit(&mut long, 100, 100, [2000, 45]);
        assert_eq!((long.rows.len(), long.graphs.is_some(), long.below.len()), (1, false, 0), "and no line is the last");
    }

    #[test]
    fn a_box_is_as_large_as_is_said_and_covers_what_is_under_it() {
        let bar = Row::Bar { name: "FRAME", pieces: vec![piece("A", 20), piece("B", 13)], whole: 50, mark: 33, over: true };
        let of = Stats { rows: vec![metric("FPS", "30.0".into(), theme::CYAN)], graphs: Some([const { Vec::new() }; GRAPHS]), below: vec![bar] };
        let (at, texels) = paint(&of, 117, 1.0).unwrap();
        assert_eq!((at, texels.len()), (size(&of, 117), (at[0] * at[1]) as usize));
        assert!(texels.iter().all(|t| t >> 24 == 255));
        let part = |t: u32| [t >> 16 & 255, t >> 8 & 255, t & 255];
        assert_eq!((part(texels[0]), part(texels[at[0] as usize - 1])), ([255, 79, 163], [92, 235, 255]));
        // Its ground alone lets something through.
        let (_, half) = paint(&of, 117, 0.5).unwrap();
        let ground = |of: &[u32]| of.iter().filter(|&&t| t >> 24 == 128).count();
        assert_eq!(ground(&half), texels.iter().filter(|&&t| t == 0xff11_0d1c).count());
        assert!(half.contains(&0x8009_070e), "multiplied by how much it covers");
    }
}
