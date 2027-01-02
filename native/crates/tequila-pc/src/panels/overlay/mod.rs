//! How the game runs, in a corner of the picture, as Darner shows it: F3 has all of it or nothing, F9 goes through its sizes (one thin strip, all of it,
//! nothing). The look is that of Darner's `overlay/` (GPL-3.0-or-later).
//!
//! All of it happens on the panels' thread, twice a second while it is open ([`EVERY`]). A panel that says the same as before is not painted again, and
//! so not copied for the card either; of the whole one only the rows that say something else are drawn ([`Painter`]). What this renderer does not know
//! has no line: when the card itself was idle, what a frame copied.
//! In the place of Darner's bar of a frame's phases is what [`render::slow`] notes: how long whatever of ours can hold a frame up took, for each
//! frame. That is the sum of all threads, so it is no part of the frame's own time.
mod draw;
pub(super) mod line;
mod look;
mod small;
mod specs;
mod stats;
pub(crate) mod temps;

pub(super) fn pc() -> String {
    specs::line()
}

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use super::Pane;
use super::figures::Figures;
use super::page::Colour;
use crate::render::figures::{Counted, Kept, Made};
use crate::render::slow::{KINDS, On};
use crate::{render, settings};
use draw::theme;
use look::{Look, Part};
#[allow(unused_imports, reason = "for Tequila's menu, which has these options")]
pub(crate) use look::set;
use small::{Few, Pen, Said};
use stats::{GRAPHS, HISTORY, Painter, Piece, Row, Stats, largest_first, metric, small, strong};

/// How often there are new figures.
pub(super) const EVERY: Duration = Duration::from_millis(500);
/// How much there is of the figures after F9: nothing, the strip, all, and nothing again.
pub(super) fn next_size(now: u8) -> u8 {
    (now + 1) % 3
}

/// How much there is of the figures after F3 (0: nothing, 1: one line, 2: all): all if there was nothing, else nothing.
pub(super) fn shown_or_not(now: u8) -> u8 {
    if now == 0 { 2 } else { 0 }
}

/// The slowest hundredth of fewer frames than this says little.
const ENOUGH: usize = 100;
/// How much of what is new counts in the bar of what held frames up: one slow frame does not throw it about.
const SMOOTH: f32 = 0.25;
/// Parts of the bars smaller than this lie together: microseconds of a frame, bytes; and bytes that are worth a line.
const LEAST_TIME: u64 = 500;
const LEAST_BYTES: u64 = 100 << 20;
const LINE_BYTES: u64 = 64 << 20;
/// A frame at thirty a second, in microseconds.
const MARK: u64 = 33_333;

/// The kinds of [`render::slow`] on the bar. Not there: the driver's long calls, what it compiles, what stood still and the wait for the window, which happen inside of others.
const HELD: [(On, &str, &str, Colour); KINDS - 4] = [
    (On::Card, "GPU", "WAITS FOR GPU", [136, 140, 150]),
    (On::Programs, "PRG", "WAITS FOR PROGRAMS", [255, 98, 124]),
    (On::Textures, "TXW", "WAITS FOR TEXTURES", [255, 140, 70]),
    (On::Making, "TXM", "TEXTURES MADE", [210, 130, 250]),
    (On::Targets, "TGT", "TARGETS MADE", [240, 110, 190]),
    (On::Mapping, "MAP", "MEMORY MAPPINGS", [180, 140, 190]),
    (On::Heaps, "HEA", "HEAPS MADE", [230, 210, 120]),
    (On::Buffers, "BUF", "BUFFERS FOLLOWED", [255, 190, 70]),
    (On::Pages, "PAG", "PAGES", [140, 210, 235]),
    (On::Lists, "EXE", "LISTS SENT", [170, 155, 255]),
    (On::Screen, "PRS", "PRESENT", [86, 156, 255]),
    (On::Memory, "WIN", "WINDOWS' MEMORY", [110, 200, 150]),
    (On::Report, "LOG", "LOG LINES", [160, 160, 120]),
];

/// The PC's memory in bytes: what of the game's is in it, and all the game has; free, all of it, and what is left with the page file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Memory {
    game: u64,
    committed: u64,
    free: u64,
    all: u64,
    left: u64,
}

impl Memory {
    fn now() -> Option<Memory> {
        let mut game = PROCESS_MEMORY_COUNTERS { cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32, ..Default::default() };
        // SAFETY: questions about this process and the system; both structures say how large they are.
        unsafe {
            let mut all: MEMORYSTATUSEX = std::mem::zeroed();
            all.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            let known = K32GetProcessMemoryInfo(windows::Win32::Foundation::HANDLE(GetCurrentProcess()), &mut game, game.cb).as_bool() && GlobalMemoryStatusEx(&mut all) != 0;
            known.then(|| Memory {
                game: game.WorkingSetSize as u64,
                committed: game.PagefileUsage as u64,
                free: all.ullAvailPhys,
                all: all.ullTotalPhys,
                left: all.ullAvailPageFile,
            })
        }
    }
}

/// For each frame since the last figures: draws, those left out, and microseconds of each kind of [`render::slow`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct Each {
    draws: f32,
    late: f32,
    held: [f32; KINDS],
}

impl Each {
    fn between(before: &Counted, now: &Counted) -> Option<Each> {
        let frames = now.frames.checked_sub(before.frames).filter(|&n| n > 0)? as f32;
        let each = |a: u64, b: u64| b.saturating_sub(a) as f32 / frames;
        let mut held: [f32; KINDS] = std::array::from_fn(|i| each(before.held[i], now.held[i]) / 1000.0);
        // (Heaps are made while memory is mapped, and noted there too.)
        held[On::Mapping as usize] = (held[On::Mapping as usize] - held[On::Heaps as usize]).max(0.0);
        Some(Each { draws: each(before.draws, now.draws), late: each(before.late, now.late), held })
    }
}

/// What the whole panel is made of.
#[derive(Clone, Debug, Default)]
struct Facts {
    numbers: Figures,
    size: [u32; 2],
    model: &'static str,
    build: &'static str,
    made: Made,
    each: Option<Each>,
    pipelines: u64,
    /// Used and given: of the card's memory, of the PC's that the card reads.
    card: [Option<[u64; 2]>; 2],
    kept: Kept,
    memory: Option<Memory>,
    warm: Option<(String, temps::Heat)>,
    specs: Vec<String>,
    graphs: [Vec<f32>; GRAPHS],
    /// What the panel itself costs a frame (microseconds).
    cost: f32,
}

fn gigabytes(bytes: u64) -> f64 {
    bytes as f64 / f64::from(1 << 30)
}

impl Facts {
    fn stats(&self, look: &Look) -> Stats {
        let n = &self.numbers;
        let mut parts: Vec<Vec<Row>> = Vec::new();
        let rate = |ms: f32| format!("{:.1}", 1000.0 / ms.max(0.001));
        if look.has(Part::Fps) {
            let mut rows = vec![strong("FPS", n.frame.map_or("-".into(), rate), theme::CYAN), metric("FRAME", n.frame.map_or("-".into(), |ms| format!("{ms:.1} MS")), theme::TEXT)];
            match n.slow.filter(|_| n.last.len() >= ENOUGH) {
                Some([hundredth, thousandth, longest]) => rows.extend([
                    metric("1% LOW", rate(hundredth) + " FPS", theme::TEXT),
                    metric("0.1% LOW", rate(thousandth) + " FPS", theme::TEXT),
                    metric("LONGEST", format!("{longest:.0} MS"), theme::MUTED),
                ]),
                None => rows.push(metric("LONGEST", "-".into(), theme::MUTED)),
            }
            parts.push(rows);
        }
        if look.has(Part::Game) {
            parts.push(vec![
                metric("CONSOLE", self.model.trim_start_matches("Xbox ").to_uppercase(), theme::TEXT),
                metric("BUILD", self.build.to_uppercase().chars().take(28).collect(), theme::MUTED),
            ]);
        }
        if look.has(Part::Picture) {
            let size = |[w, h]: [u32; 2]| format!("{w}X{h}");
            let on = |on: bool| if on { theme::MINT } else { theme::MUTED };
            let mut rows = Vec::new();
            rows.extend(self.made.upscaler.map(|(_, drawn)| metric("SCENE", size(drawn), theme::TEXT)));
            rows.push(metric("OUTPUT", size(self.size) + if self.made.hdr { "  HDR" } else { "" }, theme::TEXT));
            rows.push(match self.made.upscaler {
                Some((name, _)) => metric("UPSCALER", name.to_uppercase(), theme::CYAN),
                None => metric("UPSCALER", "TITLE'S OWN".into(), theme::MUTED),
            });
            rows.push(metric("REFLEX", ["OFF", "ON", "ON + BOOST"][usize::from(self.made.reflex.min(2))].into(), on(self.made.reflex > 0)));
            rows.push(if self.made.rays { strong("RAY TRACING", "HARDWARE (DXR)".into(), theme::PINK) } else { metric("RAY TRACING", "OFF".into(), theme::MUTED) });
            parts.push(rows);
        }
        if look.has(Part::Gpu) {
            let mut rows = Vec::new();
            if let Some(each) = &self.each {
                rows.extend([
                    metric("WAITS FOR GPU", format!("{:.1} MS", each.held[On::Card as usize] / 1000.0), theme::TEXT),
                    metric("DRAWS", format!("{:.0}", each.draws), theme::TEXT),
                    metric("DROPPED", format!("{:.0}", each.late), if each.late >= 1.0 { theme::CORAL } else { theme::MINT }),
                ]);
            }
            rows.extend(n.card.map(|busy| small("GPU", format!("{busy:.0}%"), theme::MUTED)));
            parts.push(rows);
        }
        if let Some((value, heat)) = self.warm.clone().filter(|_| look.has(Part::Warm)) {
            let colour = match heat {
                temps::Heat::Waiting => theme::MUTED,
                temps::Heat::Normal => theme::TEXT,
                temps::Heat::Hot => theme::AMBER,
            };
            let row = metric("GPU TEMP", value, colour);
            // (With the card's other lines, if they are there.)
            match parts.last_mut().filter(|_| look.has(Part::Gpu)) {
                Some(rows) => rows.push(row),
                None => parts.push(vec![row]),
            }
        }
        if look.has(Part::Memory) {
            let mut rows = Vec::new();
            if let Some(m) = self.memory {
                rows.push(metric("GAME RAM", format!("{:.1} GB", gigabytes(m.game)), theme::TEXT));
                rows.push(small("COMMIT", format!("{:.1} GB", gigabytes(m.committed)), theme::MUTED));
            }
            let of = |[used, given]: [u64; 2]| format!("{:.1}/{:.1} GB", gigabytes(used), gigabytes(given));
            if let Some(own) = self.card[0] {
                let full = own[1] > 0 && own[0] as f64 > own[1] as f64 * 0.85;
                rows.push(metric("VRAM", of(own), if full { theme::CORAL } else { theme::TEXT }));
            }
            if let Some(beside) = self.card[1] {
                rows.push(small("SHARED", of(beside), theme::MUTED));
            }
            if self.card.iter().all(Option::is_some) {
                let strayed = crate::render::strayed::bytes();
                if strayed >= crate::render::strayed::WORTH_A_WORD {
                    rows.push(small("MOVED OUT", format!("{:.1} GB", gigabytes(strayed)), theme::CORAL));
                }
            }
            parts.push(rows);
        }
        if look.has(Part::Cpu) {
            let mut rows = Vec::new();
            if let Some([game, all]) = n.processor {
                rows.push(metric("CPU GAME", format!("{game:.0}%"), theme::TEXT));
                rows.push(metric("CPU PC", format!("{all:.0}%"), theme::TEXT));
            }
            if let Some(m) = self.memory {
                let colour = if m.free < 3 << 30 { theme::AMBER } else { theme::TEXT };
                rows.push(metric("FREE RAM", format!("{:.1}/{:.0} GB", gigabytes(m.free), gigabytes(m.all)), colour));
                rows.push(small("RAM + PAGE FILE LEFT", format!("{:.1} GB", gigabytes(m.left)), theme::MUTED));
            }
            // (While some are being made, stutter and missing things come from that.)
            rows.push(if n.waiting > 0 { metric("SHADERS", format!("{} QUEUED", n.waiting), theme::AMBER) } else { metric("SHADERS", "READY".into(), theme::MUTED) });
            rows.push(small("PIPELINES", self.pipelines.to_string(), theme::MUTED));
            parts.push(rows);
        }
        if look.has(Part::Specs) {
            parts.push(self.specs.iter().cloned().map(Row::Line).collect());
        }
        if look.has(Part::Cost) {
            parts.push(vec![small("THIS PANEL", format!("{:.0} US A FRAME", self.cost), theme::MUTED)]);
        }
        parts.retain(|rows| !rows.is_empty());
        let graphs = look.has(Part::Graphs);
        Stats {
            rows: parts.join(&Row::Divider),
            graphs: graphs.then(|| self.graphs.clone()),
            below: if graphs { self.held().into_iter().chain(self.on_card()).collect() } else { Vec::new() },
        }
    }

    /// What held frames up: a bar as long as a frame and a half at thirty a second, or as all of it, and a line for each kind.
    fn held(&self) -> Vec<Row> {
        let Some(each) = &self.each else { return Vec::new() };
        let mut all: Vec<Piece> = HELD.iter().map(|&(on, short, name, colour)| Piece { short, name, amount: each.held[on as usize].round() as u64, colour }).collect();
        all.sort_by_key(|p| std::cmp::Reverse(p.amount));
        let sum: u64 = all.iter().map(|p| p.amount).sum();
        let time = |us: u64| format!("{:.1} MS", us as f64 / 1000.0);
        let bar = Row::Bar { name: "HELD UP", pieces: largest_first(&all, LEAST_TIME), whole: sum.max(MARK * 3 / 2), mark: MARK, over: true };
        let head = Row::Metric { label: "HELD UP, ALL THREADS", value: time(sum), colour: theme::TEXT, bold: true, small: true };
        [bar, head].into_iter().chain(all.iter().filter(|p| p.amount >= 50).map(|p| small(p.name, time(p.amount), p.colour))).collect()
    }

    /// The card's memory by what it is for, with a mark at what Windows gives, and what nobody has a name for at the end.
    fn on_card(&self) -> Vec<Row> {
        let Some([used, given]) = self.card[0] else { return Vec::new() };
        let k = &self.kept;
        let mut all = vec![
            Piece { short: "FIL", name: "FILES' TEXTURES", amount: k.files, colour: [86, 156, 255] },
            Piece { short: "DRW", name: "DRAWN TEXTURES", amount: k.drawn, colour: [255, 146, 72] },
            Piece { short: "BUF", name: "BUFFERS", amount: k.buffers, colour: [184, 124, 255] },
            Piece { short: "FRE", name: "HEAPS' FREE SPACE", amount: k.free, colour: [112, 132, 162] },
        ];
        let mut pieces = largest_first(&all, LEAST_BYTES);
        let named: u64 = all.iter().map(|p| p.amount).sum();
        if used > named {
            let rest = Piece { short: "UNK", name: "NAMED BY NO POOL", amount: used - named, colour: [84, 92, 110] };
            pieces.push(rest.clone());
            all.push(rest);
        }
        all.sort_by_key(|p| std::cmp::Reverse(p.amount));
        let bar = Row::Bar { name: "VRAM", pieces, whole: named.max(given).max(used), mark: given, over: false };
        let lines = all.iter().filter(|p| p.amount >= LINE_BYTES).map(|p| small(p.name, format!("{:.2} GB", gigabytes(p.amount)), p.colour));
        [bar].into_iter().chain(lines).collect()
    }
}

/// What a panel was painted from.
#[derive(Clone, Debug, PartialEq)]
enum Says {
    Little(Said),
    All(Stats),
}

/// The panel while it is open.
#[derive(Default)]
pub(super) struct Overlay {
    pen: Option<Pen>,
    painter: Painter,
    counted: Option<Counted>,
    each: Option<Each>,
    sampled: Option<Instant>,
    graphs: [VecDeque<f32>; GRAPHS],
    cost: f32,
    /// What was painted last, for which picture and in which size, and how it came out.
    before: Option<(Says, Look, [u32; 2], u32, Arc<Pane>)>,
    failed: bool,
}

impl Overlay {
    /// The panel with these figures for a picture of this size: all of it, or one line. None: it cannot be painted.
    pub(super) fn pane(&mut self, numbers: &Figures, all: bool, picture: [u32; 2], now: Instant) -> Option<Arc<Pane>> {
        let (began, look) = (Instant::now(), look::now());
        let says = if all {
            Says::All(self.facts(numbers, picture, now, &look).stats(&look))
        } else {
            let slow = numbers.slow.filter(|_| numbers.last.len() >= ENOUGH).map(|s| s[0]);
            let celsius = if look.has(Part::Warm) { temps::celsius() } else { None };
            let few = Few {
                frame: numbers.frame,
                slow,
                shown: numbers.shown,
                card: numbers.card,
                processor: numbers.processor.map(|p| p[1]),
                celsius,
                card_memory: render::figures::segments()[0],
                memory: numbers.memory.map(|m| m[0]),
            };
            Says::Little(Said::of(&few, &look))
        };
        let pane = self.painted(says, look, picture, settings::panel_scale(), settings::panel_corner());
        if let (true, Some(ms)) = (all, numbers.frame) {
            let cost = began.elapsed().as_micros() as f32 * ms / EVERY.as_millis() as f32;
            self.cost += SMOOTH * (cost - self.cost);
        }
        match pane {
            Ok(pane) => Some(pane),
            Err(why) => {
                if !std::mem::replace(&mut self.failed, true) {
                    tracing::warn!("panels: the figures: {why}");
                }
                None
            }
        }
    }

    fn facts(&mut self, numbers: &Figures, size: [u32; 2], now: Instant, look: &Look) -> Facts {
        let (card, memory, counted) = (render::figures::segments(), Memory::now(), render::figures::counted());
        // (Another picture or size of the panel comes in between, and is no new sample.)
        if self.sampled.is_none_or(|at| now.saturating_duration_since(at) >= EVERY * 9 / 10) {
            self.sampled = Some(now);
            let new = self.counted.replace(counted).and_then(|before| Each::between(&before, &counted));
            self.each = match (self.each, new) {
                (Some(old), Some(new)) => Some(Each { held: std::array::from_fn(|i| old.held[i] + SMOOTH * (new.held[i] - old.held[i])), ..new }),
                (old, new) => new.or(old),
            };
            let part = |used: u64, all: u64| if all > 0 { used as f32 / all as f32 } else { 0.0 };
            let samples = [
                Some(numbers.frame.map_or(0.0, |ms| 1000.0 / ms.max(0.001) / 60.0)),
                Some(numbers.processor.map_or(0.0, |p| p[0] / 100.0)),
                Some(memory.map_or(0.0, |m| 1.0 - part(m.free, m.all))),
                card[0].filter(|&[_, given]| given != 0).map(|[used, given]| part(used, given)),
            ];
            for (graph, sample) in self.graphs.iter_mut().zip(samples) {
                let Some(sample) = sample else {
                    graph.clear();
                    continue;
                };
                graph.push_back(sample.clamp(0.0, 1.0));
                if graph.len() > HISTORY {
                    graph.pop_front();
                }
            }
        }
        Facts {
            numbers: numbers.clone(),
            size,
            model: crate::system::model(),
            build: option_env!("TEQUILA_BUILD_ID").unwrap_or("dev"),
            made: render::figures::made(size),
            each: self.each,
            pipelines: counted.pipelines,
            card,
            kept: render::figures::kept(),
            memory,
            warm: if look.has(Part::Warm) { temps::row(temps::gpu()) } else { None },
            specs: specs::lines(memory.map_or(0, |m| m.all)),
            graphs: self.graphs.each_ref().map(|g| g.iter().copied().collect()),
            cost: self.cost,
        }
    }

    /// `scale`: how much larger than usual the player wants it; `right`: on which side, unless `look` says it.
    fn painted(&mut self, says: Says, mut look: Look, picture: [u32; 2], scale: f32, corner: [bool; 2]) -> Result<Arc<Pane>, String> {
        let [width, height] = picture;
        let percent = (scale * 100.0).round() as u32;
        let corner = look.corner.unwrap_or(corner);
        look.corner = Some(corner);
        if let Some((said, looked, over, large, pane)) = &self.before
            && (said, looked, over, large) == (&says, &look, &picture, &percent)
        {
            return Ok(pane.clone());
        }
        // (The strip lies at the picture's edges.)
        let margin = if matches!(says, Says::All(_)) { (14 * height).div_ceil(941) } else { 0 };
        // (`LARP_PC_OVERLAY_OPT=0`: every row of the whole panel is drawn anew.)
        let mut by_rows = false;
        let (size, texels) = match &says {
            Says::Little(said) => {
                self.painter = Painter::default();
                let pen = match &mut self.pen {
                    Some(pen) => pen,
                    none => none.insert(Pen::new()?),
                };
                said.paint(pen, height, scale, (1.5 * look.opacity).min(1.0), look.colours())
            }
            Says::All(stats) => {
                let mut stats = stats.clone();
                let usual = look.percent.unwrap_or_else(|| draw::scale_for(height));
                let room = [width, height].map(|n| n.saturating_sub(2 * margin));
                let percent = stats::fit(&mut stats, usual, (usual as f32 * scale).round() as u32, room);
                let ground = 1.0 - look.see;
                let painted = if small::keeps() { self.painter.paint(&stats, percent, ground) } else { None };
                by_rows = painted.is_some();
                painted.map_or_else(|| stats::paint(&stats, percent, ground), Ok)?
            }
        };
        let at = std::array::from_fn(|i| {
            let free = picture[i].saturating_sub(size[i]);
            if corner[i] { free.saturating_sub(margin) } else { margin.min(free) }
        });
        let pane = Arc::new(Pane { at, size, texels });
        if by_rows {
            self.painter.laid(&pane);
        }
        self.before = Some((says, look, picture, percent, pane.clone()));
        Ok(pane)
    }
}

#[cfg(test)]
mod tests;
