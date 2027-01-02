//! What the parts of a frame cost, for the journal. It asks for that on its level 4 ([`Clock::told`]); then draws are told apart by the shape of what they
//! draw into, which is the same in every session, and lists of our own by who made them. In a burst ([`crate::journal::bursts`]) it is told of each list by
//! itself, and draws by their programs too.
use super::*;
use std::collections::HashSet;

/// Of a list's timestamps so many may go to single programs in a burst of the journal's: the rest stay for what comes behind them.
const FINE: usize = 384;

/// Lists of a burst that wait to be told of.
const KEPT: usize = 1 << 15;

/// What the clock keeps for the journal. Nothing: it does not ask, and the clock is as without it.
#[derive(Default)]
pub(super) struct Journal {
    /// Since the start.
    all: Option<Mutex<All>>,
    /// Nobody else reads the clock: [`Clock::line`] empties the sums, and without it they would only grow.
    pub(super) alone: bool,
    /// A queue nothing runs on, to ask what time it is for the card.
    asks: Option<ID3D12CommandQueue>,
    /// The lists of a burst, and for its kinds of draws the kind each belongs to as a rule.
    kept: Mutex<VecDeque<List>>,
    coarse: Mutex<HashMap<u64, u64>>,
}

/// A list of a burst: its queue, its place, where each kind of work began, and its end.
struct List {
    queue: usize,
    number: usize,
    kinds: Vec<u64>,
    at: Vec<u64>,
}

impl Journal {
    pub(super) fn frame(&self) {
        if let Some(all) = &self.all {
            lock(all).frames += 1;
        }
    }
}

/// Since the start: frames, lists that had no clock, and of each kind on the graphics queue or beside it the ticks and stretches.
#[derive(Default)]
struct All {
    frames: u64,
    without: u64,
    kinds: HashMap<(usize, u64), (u64, u64)>,
}

/// A part of the frames as the journal has it: nanoseconds and how often it began, since the start.
pub(crate) struct Part {
    pub(crate) name: String,
    pub(crate) beside: bool,
    pub(crate) time: u64,
    pub(crate) times: u64,
}

pub(crate) struct Told {
    pub(crate) frames: u64,
    pub(crate) without: u64,
    pub(crate) parts: Vec<Part>,
}

/// The card was at one kind of work of a list, on the journal's clock (nanoseconds).
pub(crate) struct Stretch<'a> {
    pub(crate) name: &'a str,
    pub(crate) list: usize,
    pub(crate) queue: usize,
    pub(crate) began: u64,
    pub(crate) lasted: u64,
}

static ASKED: OnceLock<bool> = OnceLock::new();

/// Whether the journal wants to know what the parts of a frame cost.
pub(super) fn asked() -> bool {
    *ASKED.get_or_init(crate::journal::asks_what_parts_cost)
}

/// Whether parts are to have names that are the same in every session.
#[inline]
pub(crate) fn lasting() -> bool {
    ASKED.get() == Some(&true)
}

/// What a buffer of so many bytes is like, for [`crate::journal`]'s own timestamps.
pub(crate) fn room(bytes: u64) -> D3D12_RESOURCE_DESC {
    crate::render::space::buffer_desc(bytes, D3D12_RESOURCE_FLAG_NONE)
}

/// The journal's own name for a list of ours, the same in all its files.
pub(super) fn name(at: &std::panic::Location<'_>) -> String {
    format!("ours {}:{}", at.file().rsplit(['/', '\\']).next().unwrap_or("?"), at.line())
}

impl Clock {
    /// The same clock for the journal too, or for it `alone`.
    pub(super) fn for_journal(mut self, device: &ID3D12Device, alone: bool, asks: bool) -> Result<Clock, String> {
        if asks {
            // SAFETY: a plain creation.
            let queue: ID3D12CommandQueue = unsafe { device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()) }.map_err(err("a queue to ask"))?;
            crate::journal::lab_prepare(device);
            self.journal = Journal { all: Some(Mutex::default()), alone, asks: Some(queue), ..Default::default() };
        }
        Ok(self)
    }

    /// The same in a burst of the journal's, where a draw is also told by its programs: `fine` and its name. The sums know it by `kind` only.
    pub(crate) fn mark_fine(&self, open: &mut Open, kind: u64, name: impl FnOnce() -> String, fine: u64, fine_name: impl FnOnce() -> String) {
        if open.marks.len() >= FINE {
            return self.mark(open, kind, name);
        }
        if lock(&self.journal.coarse).insert(fine, kind).is_none() {
            lock(&self.names).entry(kind).or_insert_with(name);
        }
        self.mark(open, fine, fine_name);
    }

    /// The card is through with a list, as in [`Clock::landed`]. Whether anybody else wants to know.
    pub(super) fn tells(&self, which: usize, number: usize, marks: &[u64]) -> bool {
        let queue = usize::from(which != 0);
        let known = number < LISTS && !marks.is_empty();
        // SAFETY: the answers of this list, which the card has written: its list is through, and is not used again before this call is.
        let at = if known { unsafe { std::slice::from_raw_parts((self.seen as *const u64).add(number * MARKS), marks.len() + 1) } } else { &[] };
        if let Some(all) = &self.journal.all {
            let mut all = lock(all);
            all.without += u64::from(!known);
            let coarse = lock(&self.journal.coarse);
            let mut before = None;
            for (&kind, at) in marks.iter().zip(at.windows(2)) {
                let kind = coarse.get(&kind).copied().unwrap_or(kind);
                let k = all.kinds.entry((queue, kind)).or_default();
                (k.0, k.1) = (k.0 + at[1].saturating_sub(at[0]), k.1 + u64::from(before.replace(kind) != Some(kind)));
            }
        }
        if known && crate::journal::wants_stretches() {
            let mut kept = lock(&self.journal.kept);
            if kept.len() < KEPT {
                kept.push_back(List { queue: which, number, kinds: marks.to_vec(), at: at.to_vec() });
            }
        }
        !self.journal.alone
    }

    /// Tells of the lists that were kept, whole ones and about so many stretches at the most; the others stay for the next time.
    pub(crate) fn stretches(&self, most: usize, mut tell: impl FnMut(Stretch)) {
        let lists: Vec<List> = {
            let mut kept = lock(&self.journal.kept);
            let mut sum = 0;
            let fits = |l: &&List| {
                let more = sum < most;
                sum += l.kinds.len();
                more
            };
            let n = kept.iter().take_while(fits).count();
            kept.drain(..n).collect()
        };
        if lists.is_empty() {
            return;
        }
        let Some((ticks, then)) = self.now() else { return };
        // (Nobody who records waits for the telling.)
        let names: HashMap<u64, String> = {
            let all = lock(&self.names);
            let kinds: HashSet<u64> = lists.iter().flat_map(|l| l.kinds.iter().copied()).collect();
            kinds.into_iter().filter_map(|kind| Some((kind, all.get(&kind)?.clone()))).collect()
        };
        let ns = |ticks: u64| (ticks as f64 / self.rate * 1e6) as u64;
        // (The card may have gone on since it was asked.)
        let when = |at: u64| if at <= ticks { then.saturating_sub(ns(ticks - at)) } else { then + ns(at - ticks) };
        for l in &lists {
            for (kind, at) in l.kinds.iter().zip(l.at.windows(2)) {
                let name = names.get(kind).map_or("?", String::as_str);
                tell(Stretch { name, list: l.number, queue: l.queue, began: when(at[0]), lasted: ns(at[1].saturating_sub(at[0])) });
            }
        }
    }

    /// The card's time and the journal's at the same moment.
    fn now(&self) -> Option<(u64, u64)> {
        let (mut card, mut cpu, mut now, mut rate) = (0, 0, 0, 0);
        // SAFETY: plain questions, with places for the answers.
        unsafe {
            self.journal.asks.as_ref()?.GetClockCalibration(&mut card, &mut cpu).ok()?;
            windows_sys::Win32::System::Performance::QueryPerformanceCounter(&mut now);
            windows_sys::Win32::System::Performance::QueryPerformanceFrequency(&mut rate);
        }
        let journal = tequila_journal::since_it_began()?;
        let since = (now as u64).saturating_sub(cpu) as f64 / rate.max(1) as f64 * 1e9;
        Some((card, journal.saturating_sub(since as u64)))
    }

    /// What each part has cost since the start. None: the journal did not ask for it when the clock was made.
    pub(crate) fn told(&self) -> Option<Told> {
        let (frames, without, kinds) = {
            let all = lock(self.journal.all.as_ref()?);
            (all.frames, all.without, all.kinds.iter().map(|(&of, &sum)| (of, sum)).collect::<Vec<_>>())
        };
        let names = lock(&self.names);
        let part = |((queue, kind), (ticks, times))| Part {
            name: names.get(&kind).cloned().unwrap_or_else(|| "?".into()),
            beside: queue != 0,
            time: (ticks as f64 / self.rate * 1e6) as u64,
            times,
        };
        Some(Told { frames, without, parts: kinds.into_iter().map(part).collect() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::Gpu;
    use windows::core::Interface;

    /// In a burst draws are told by their programs, but the sums stay what they are without one.
    #[test]
    fn draws_told_by_their_programs_count_as_one_kind() {
        let Some(gpu) = Gpu::get() else { return };
        let clock = Clock::new(&gpu.device).and_then(|c| c.for_journal(&gpu.device, true, true)).expect("a clock");
        let mut marks = Vec::new();
        gpu.run(|list| {
            let mut open = Open { list: list.cast().unwrap(), number: 5, name: 0, marks: Vec::new(), crumbs: Vec::new(), behind: 0, leads: None, traces: false, touch: None, holds: Vec::new() };
            for (kind, fine) in [(100, 21), (100, 22), (200, 23), (100, 21)] {
                clock.mark_fine(&mut open, kind, || format!("draws to {kind}"), fine, || format!("draws ps={fine} to {kind}"));
            }
            clock.close(&mut open);
            marks = open.marks;
        });
        assert_eq!(marks, [21, 22, 23, 21]);
        clock.landed(0, 5, &marks);
        let mut told: Vec<_> = clock.told().unwrap().parts.into_iter().map(|p| (p.name, p.times)).collect();
        told.sort();
        assert_eq!(told, [("draws to 100".to_owned(), 2), ("draws to 200".to_owned(), 1)]);
        // (Without a journal nobody knows what time that was.)
        clock.stretches(10, |_| panic!("no burst asked for them"));
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }

    /// The journal has the same as a report, and it stays when one was made.
    #[test]
    fn what_the_journal_has_stays_when_a_report_was_made() {
        let Some(gpu) = Gpu::get() else { return };
        let clock = Clock::new(&gpu.device).and_then(|c| c.for_journal(&gpu.device, false, true)).expect("a clock");
        let bytes = 32 << 20;
        let made = || crate::render::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
        let (from, to) = (made(), made());
        for number in [3usize, 7] {
            let mut marks = Vec::new();
            gpu.run(|list| {
                let mut open = Open { list: list.cast().unwrap(), number, name: 0, marks: Vec::new(), crumbs: Vec::new(), behind: 0, leads: None, traces: false, touch: None, holds: Vec::new() };
                clock.mark(&mut open, 11, || "a large copy".into());
                // SAFETY: buffers of this size; nobody else uses them.
                unsafe { open.list.CopyBufferRegion(&to, 0, &from, 0, bytes) };
                clock.mark(&mut open, 12, || "a small one".into());
                // SAFETY: as above.
                unsafe { open.list.CopyBufferRegion(&to, 0, &from, 0, 256) };
                clock.close(&mut open);
                marks = open.marks;
            });
            clock.landed(0, number, &marks);
        }
        clock.landed(1, LISTS, &[11]);
        (0..2).for_each(|_| clock.frame());
        let told = |name: &str| clock.told().unwrap().parts.into_iter().find(|p| p.name == name).unwrap();
        let (large, small) = (told("a large copy"), told("a small one"));
        assert!(large.times == 2 && !large.beside && large.time > small.time && large.time > 0);
        let line = clock.line();
        assert!(line.contains("over 2 frames") && line.contains("a large copy"), "{line}");
        assert_eq!((told("a large copy").time, clock.told().map(|t| (t.frames, t.without))), (large.time, Some((2, 1))));
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}
