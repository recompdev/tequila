//! The card's time of our lists, by what they do (`LARP_PC_RENDER_TIMES`: 1 by programs of dispatches and by targets of draws, 2 by programs of
//! draws too; without it there is no clock, and nothing of it is done). `LARP_PC_RENDER_TIMES_NAMED=<n>`: so many kinds are named.
//!
//! A list takes a timestamp of the card's wherever the kind of its work changes, and one at its end. When the card is through with it
//! ([`super::submit`] knows), the time between two of them is added to what the work was. Nothing waits for a timestamp. Work of two kinds that
//! overlaps on the card counts for the later one, and a queue's time holds whatever the other queue's work took from it.
//!
//! With work on more than one queue the report also says how long each of them worked and how long two did at once ([`beside`]), and with
//! `LARP_PC_RENDER_TIMELINE=<folder>` the last lists before each report are written there, one a line: the queue, when it began and ended, and what
//! was in it. (The timings across queues assume their timestamps can be compared directly; the clock does not calibrate individual queues.)
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use super::recorder::Open;
use super::submit::CARDS;
use crate::d3d::err;

/// Timestamps of a list at most: what comes behind the last but one counts for the kind before. (With 64, long lists of dispatches gave their second half
/// to one program, and the structures for rays had no line.)
const MARKS: usize = 512;
/// Lists that have some, by their number.
const LISTS: usize = 2048;
/// Lists a timeline has: some ten frames.
const LINED: usize = 1700;
/// Kinds a report names, on the graphics queue and on the compute queue.
const NAMED: [usize; 2] = [36, 14];

/// The end of a list: what goes back to its layout between lists.
pub(crate) const HOME: u64 = 1;
pub(crate) const COPIES: u64 = 2;
pub(crate) const CLEARS: u64 = 3;
pub(crate) const ASIDE: u64 = 4;
pub(crate) const STRUCTURES: u64 = 5;
pub(crate) const ROWS: u64 = 6;
/// Of the structures for rays: what is unpacked and looked up for them, and those of instances.
pub(crate) const UNPACKING: u64 = 7;
pub(crate) const TOPS: u64 = 8;
/// What keeps the card awake ([`super::cardawake`]).
const AWAKE: u64 = 9;

/// The kind of the work of ours recorded from `at` ([`super::recorder`]'s lists of our own), so that the report says where each comes from
/// instead of one line for all of them. Above every kind of [`super::recorder`]'s own numbers, as programs are.
pub(crate) fn ours_kind(at: &std::panic::Location<'_>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (at.file(), at.line()).hash(&mut hasher);
    hasher.finish() | 1 << 63
}

/// What the work of ours recorded from `at` is called: `of our own: render/pt/gpu.rs:812`.
pub(crate) fn ours_name(at: &std::panic::Location<'_>) -> String {
    let file = at.file().replace('\\', "/");
    let short = file.rsplit_once("/src/").map_or(file.as_str(), |(_, rest)| rest);
    format!("of our own: {short}:{}", at.line())
}

/// What those are called ([`super::trail`]).
pub(super) fn called(kind: u64) -> &'static str {
    match kind {
        HOME => "back to the layouts between lists",
        COPIES => "copies",
        CLEARS => "clears",
        ASIDE => "of our own",
        STRUCTURES => "structures for rays",
        ROWS => "rows for the title's processor",
        UNPACKING => "structures for rays: unpacking",
        TOPS => "structures for rays: of instances",
        _ => "?",
    }
}

pub(crate) struct Clock {
    heap: ID3D12QueryHeap,
    answers: ID3D12Resource,
    /// The answers, for the processor.
    seen: usize,
    /// Ticks of a millisecond.
    rate: f64,
    sums: Mutex<Sums>,
    names: Mutex<HashMap<u64, String>>,
    /// For timelines: the names of lists that are closed, by their numbers.
    called: Mutex<HashMap<usize, u64>>,
    /// Where timelines go, how many there are, and the lists of the next one.
    lined: Option<(PathBuf, Mutex<(u32, VecDeque<Lined>)>)>,
}

/// Since the last report.
#[derive(Default)]
struct Sums {
    frames: u64,
    /// Ticks and stretches of a kind, by queue.
    kinds: HashMap<(usize, u64), (u64, u64)>,
    /// Lists beyond [`LISTS`].
    without: u64,
    /// When each list ran, and on which of the card's queues.
    spans: Vec<Span>,
    /// ... and what keeps the card awake, on a queue of its own.
    counts: Vec<[u64; 2]>,
}

/// From when until when, and which queue.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Span {
    from: u64,
    to: u64,
    queue: usize,
}

/// A list of the timeline: its queue, its name (as in the notes of [`super::labels`]), where each kind of work began, and its end.
struct Lined {
    queue: usize,
    name: u64,
    kinds: Vec<u64>,
    at: Vec<u64>,
}

/// How long each queue worked, and how long the first one and any other did at once, in ticks.
fn beside(mut spans: Vec<Span>) -> ([u64; CARDS], u64) {
    spans.sort_unstable_by_key(|s| s.from);
    let mut busy = [0; CARDS];
    let mut until = [0; CARDS];
    let mut both = 0;
    for s in &spans {
        let from = s.from.max(until[s.queue]);
        if s.to <= from {
            continue;
        }
        busy[s.queue] += s.to - from;
        until[s.queue] = s.to;
    }
    // (Of the compute queues one after the other: what two of them do at once counts once.)
    let one = |first: bool| {
        let mut all: Vec<(u64, u64)> = Vec::new();
        for s in spans.iter().filter(|s| (s.queue == 0) == first) {
            match all.last_mut() {
                Some(last) if s.from <= last.1 => last.1 = last.1.max(s.to),
                _ => all.push((s.from, s.to)),
            }
        }
        all
    };
    let (graphics, others) = (one(true), one(false));
    let mut i = 0;
    for &(from, to) in &others {
        while i < graphics.len() && graphics[i].1 <= from {
            i += 1;
        }
        both += graphics[i..].iter().take_while(|g| g.0 < to).map(|g| g.1.min(to) - g.0.max(from)).sum::<u64>();
    }
    (busy, both)
}

/// What keeps the card awake and the lists: for how long each queue had some at the same time, how many lists began while a count ran, and how long the
/// count went on behind such a beginning at the most.
fn against(counts: &[[u64; 2]], spans: &[Span]) -> ([u64; CARDS], usize, u64) {
    let (mut at_once, mut began, mut longest) = ([0; CARDS], 0, 0);
    for &[from, to] in counts {
        for s in spans {
            at_once[s.queue] += s.to.min(to).saturating_sub(s.from.max(from));
            if (from..to).contains(&s.from) {
                began += 1;
                longest = longest.max(to - s.from);
            }
        }
    }
    (at_once, began, longest)
}

/// How often no queue had anything to do for at least so long, and how long in all: then the card waited for the processor, or did what has no clock. (Sorts them.)
fn idle(spans: &mut [Span], least: u64) -> (u64, u64) {
    spans.sort_unstable_by_key(|s| s.from);
    let (mut until, mut times, mut ticks) = (spans.first().map_or(0, |s| s.from), 0, 0);
    for s in spans {
        let gap = s.from.saturating_sub(until);
        if gap >= least.max(1) {
            times += 1;
            ticks += gap;
        }
        until = until.max(s.to);
    }
    (times, ticks)
}

#[derive(Default, Clone, Copy)]
struct Queue {
    first: u64,
    last: u64,
    busy: u64,
    lists: u64,
}

/// The work of the two groups of queues, and the gaps in their work. This assumes comparable timestamps, as does `beside`.
fn queue_times(spans: &mut [Span], least: u64) -> ([Queue; 2], (u64, u64)) {
    // (Lists land in queue order, not necessarily in time order. Counting the gaps already sorts them by time.)
    let gaps = idle(spans, least);
    let mut queues = [Queue::default(); 2];
    let mut seen = [false; 2];
    for &Span { from, to, queue } in spans.iter() {
        let group = usize::from(queue != 0);
        let q = &mut queues[group];
        q.lists += 1;
        if to < from {
            continue;
        }
        if !seen[group] {
            (q.first, q.last) = (from, from);
            seen[group] = true;
        }
        q.busy += to.saturating_sub(from.max(q.last));
        q.last = q.last.max(to);
    }
    (queues, gaps)
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Clock {
    pub(crate) fn new(device: &ID3D12Device) -> Result<Clock, String> {
        let count = (MARKS * LISTS) as u32;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        let desc = super::space::buffer_desc(u64::from(count) * 8, D3D12_RESOURCE_FLAG_NONE);
        // SAFETY: plain creations; the descriptions live for the calls. The buffer stays mapped as long as it lives.
        unsafe {
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).map_err(err("a queue to ask"))?;
            let rate = queue.GetTimestampFrequency().map_err(err("the card's clock"))? as f64 / 1000.0;
            let mut marks: Option<ID3D12QueryHeap> = None;
            let of = D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: count, NodeMask: 0 };
            device.CreateQueryHeap(&of, &mut marks).map_err(err("timestamps"))?;
            let mut answers: Option<ID3D12Resource> = None;
            device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut answers)
                .map_err(err("room for timestamps"))?;
            let (heap, answers) = (marks.ok_or("no timestamps")?, answers.ok_or("no room for timestamps")?);
            let mut seen = std::ptr::null_mut();
            answers.Map(0, None, Some(&mut seen)).map_err(err("timestamps for the processor"))?;
            Ok(Clock { heap, answers, seen: seen as usize, rate, sums: Mutex::default(), names: Mutex::default(), called: Mutex::default(), lined: lined() })
        }
    }

    /// What is recorded from here on is work of this kind; `name` says what that is, the first time.
    pub(crate) fn mark(&self, open: &mut Open, kind: u64, name: impl FnOnce() -> String) {
        if open.number >= LISTS || open.marks.len() >= MARKS - 1 || open.marks.last() == Some(&kind) {
            return;
        }
        // SAFETY: a list that is open; a place of its own in the heap.
        unsafe { open.list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, (open.number * MARKS + open.marks.len()) as u32) };
        open.marks.push(kind);
        lock(&self.names).entry(kind).or_insert_with(name);
    }

    /// The list is closed next.
    pub(crate) fn close(&self, open: &mut Open) {
        if open.marks.is_empty() {
            return;
        }
        if self.lined.is_some() {
            lock(&self.called).insert(open.number, open.name);
        }
        let first = (open.number * MARKS) as u32;
        let count = open.marks.len() as u32;
        // SAFETY: as above; the answers have a place for each.
        unsafe {
            open.list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first + count);
            open.list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first, count + 1, &self.answers, u64::from(first) * 8);
        }
    }

    /// The card is through with list `number`, which ran on its queue `which` behind those that were told of before.
    pub(crate) fn landed(&self, which: usize, number: usize, marks: &[u64]) {
        let queue = usize::from(which != 0);
        let mut s = lock(&self.sums);
        if number >= LISTS || marks.is_empty() {
            s.without += 1;
            return;
        }
        // SAFETY: the answers of this list, which the card has written: its list is through, and is not used again before this call is.
        let at = unsafe { std::slice::from_raw_parts((self.seen as *const u64).add(number * MARKS), marks.len() + 1) };
        for (i, &kind) in marks.iter().enumerate() {
            let k = s.kinds.entry((queue, kind)).or_default();
            k.0 += at[i + 1].saturating_sub(at[i]);
            k.1 += 1;
        }
        let (from, to) = (at[0], at[marks.len()]);
        s.spans.push(Span { from, to, queue: which });
        if let Some((_, lists)) = &self.lined {
            let lists = &mut lock(lists).1;
            if lists.len() == LINED {
                lists.pop_front();
            }
            let name = lock(&self.called).remove(&number).unwrap_or(0);
            lists.push_back(Lined { queue: which, name, kinds: marks.to_vec(), at: at.to_vec() });
        }
    }

    /// What keeps the card awake ran from then until then.
    pub(crate) fn counted(&self, ran: [u64; 2]) {
        lock(&self.sums).counts.push(ran);
        if let Some((_, lists)) = &self.lined {
            lock(&self.names).entry(AWAKE).or_insert_with(|| "keeps the card awake".into());
            let lists = &mut lock(lists).1;
            if lists.len() == LINED {
                lists.pop_front();
            }
            lists.push_back(Lined { queue: CARDS, name: 0, kinds: vec![AWAKE], at: ran.to_vec() });
        }
    }

    pub(crate) fn frame(&self) {
        lock(&self.sums).frames += 1;
    }

    /// The last lists, for a file: a line each, by their beginnings. Times in microseconds from the first one's.
    fn timeline(&self) -> String {
        let Some((_, lists)) = &self.lined else { return String::new() };
        let mut all: Vec<Lined> = lock(lists).1.drain(..).collect();
        all.sort_by_key(|l| l.at[0]);
        let first = all.first().map_or(0, |l| l.at[0]);
        let us = |t: u64| t.saturating_sub(first) as f64 * 1000.0 / self.rate;
        let names = lock(&self.names);
        let mut text = String::new();
        for l in &all {
            let end = l.at[l.kinds.len()];
            text.push_str(&format!("{} {:.1} {:.1} {:.1} #{}", l.queue, us(l.at[0]), us(end), us(end) - us(l.at[0]), l.name));
            for (i, kind) in l.kinds.iter().enumerate() {
                text.push_str(&format!(" | {:.1} {}", us(l.at[i + 1]) - us(l.at[i]), names.get(kind).map_or("?", |n| n.as_str())));
            }
            text.push('\n');
        }
        text
    }

    /// The time since the last report, per frame.
    pub(crate) fn line(&self) -> String {
        if let Some((folder, lists)) = &self.lined {
            let n = {
                let n = &mut lock(lists).0;
                *n += 1;
                *n
            };
            if let Err(e) = std::fs::write(folder.join(format!("timeline-{n}.txt")), self.timeline()) {
                tracing::warn!("PC renderer: no timeline in {}: {e}", folder.display());
            }
        }
        let mut s = std::mem::take(&mut *lock(&self.sums));
        let names = lock(&self.names);
        let frames = s.frames.max(1) as f64;
        let ms = |ticks: u64| ticks as f64 / self.rate / frames;
        let mut text = format!("the card's time per frame over {} frames ({} lists had no clock):", s.frames, s.without);
        let (queues, (times, ticks)) = queue_times(&mut s.spans, self.rate as u64);
        for (n, q) in queues.iter().enumerate() {
            let mut kinds: Vec<(u64, u64, u64)> = s.kinds.iter().filter(|((of, _), _)| *of == n).map(|((_, k), (t, c))| (*t, *c, *k)).collect();
            kinds.sort_by_key(|k| std::cmp::Reverse(k.0));
            let shown = kinds.len().min(named(n));
            text.push_str(&format!(
                " the {} queue worked {:.2} ms of {:.2} in {:.0} lists, {:.2} ms of it in {} kinds more than these:",
                ["graphics", "compute"][n],
                ms(q.busy),
                ms(q.last - q.first),
                q.lists as f64 / frames,
                ms(kinds[shown..].iter().map(|k| k.0).sum()),
                kinds.len() - shown,
            ));
            for (ticks, count, kind) in &kinds[..shown] {
                let name = names.get(kind).map_or("?", |n| n.as_str());
                text.push_str(&format!(" | {:.3} ms ({:.1}x) {name}", ms(*ticks), *count as f64 / frames));
            }
            text.push(';');
        }
        // (What puts the picture on the screen has no clock: 0.35 to 0.55 ms at a frame's end look like a gap.)
        text.push_str(&format!(" no queue had work {times} times for 1 ms or longer, {:.1} ms in all;", ticks as f64 / self.rate));
        if !s.counts.is_empty() {
            let all = |t: u64| t as f64 / self.rate;
            let took = |c: &[u64; 2]| c[1].saturating_sub(c[0]);
            let (at_once, began, longest) = against(&s.counts, &s.spans);
            text.push_str(&format!(
                " kept awake by {} counts, {:.1} ms in all and {:.2} the longest, beside lists of each queue for {} ms, {began} lists began while one ran, which \
                 went on for {:.2} ms at the most;",
                s.counts.len(),
                all(s.counts.iter().map(took).sum()),
                all(s.counts.iter().map(took).max().unwrap_or(0)),
                at_once.map(|t| format!("{:.2}", all(t))).join("+"),
                all(longest),
            ));
        }
        let (busy, both) = beside(std::mem::take(&mut s.spans));
        if busy[1..].iter().any(|&b| b != 0) {
            let each: Vec<String> = busy.iter().map(|&b| format!("{:.2}", ms(b))).collect();
            text.push_str(&format!(" by queue {} ms, {:.2} ms of the graphics queue's beside another;", each.join("+"), ms(both)));
        }
        text
    }
}

// SAFETY: D3D12 objects are free-threaded; a list's place among the answers is its own.
unsafe impl Send for Clock {}
// SAFETY: as above.
unsafe impl Sync for Clock {}

static CLOCK: OnceLock<Option<Clock>> = OnceLock::new();

/// 0: no clock is wanted. (`LARP_CARD_TIMES=1` is Tequila's name for the first report.)
pub(crate) fn wanted() -> u32 {
    static WANTED: OnceLock<u32> = OnceLock::new();
    let says = |name| std::env::var(name).ok();
    let any = |v: String| u32::from(!matches!(v.trim(), "" | "0"));
    *WANTED.get_or_init(|| says("LARP_PC_RENDER_TIMES").and_then(|v| v.trim().parse().ok()).or_else(|| says("LARP_CARD_TIMES").map(any)).unwrap_or(0))
}

/// `LARP_PC_RENDER_TIMELINE=<folder>`: see the module.
fn lined() -> Option<(PathBuf, Mutex<(u32, VecDeque<Lined>)>)> {
    let folder = PathBuf::from(std::env::var_os("LARP_PC_RENDER_TIMELINE").filter(|f| !f.is_empty())?);
    if let Err(e) = std::fs::create_dir_all(&folder) {
        tracing::warn!("PC renderer: no timelines in {}: {e}", folder.display());
        return None;
    }
    Some((folder, Mutex::default()))
}

/// Kinds a report names of a queue.
fn named(queue: usize) -> usize {
    static ALL: OnceLock<Option<usize>> = OnceLock::new();
    ALL.get_or_init(|| std::env::var("LARP_PC_RENDER_TIMES_NAMED").ok()?.trim().parse().ok()).unwrap_or(NAMED[queue])
}

/// Starts the clock, if one is wanted.
pub(crate) fn start(device: &ID3D12Device) {
    CLOCK.get_or_init(|| {
        if wanted() == 0 {
            return None;
        }
        Clock::new(device).inspect_err(|why| tracing::warn!(why, "PC renderer: no clock of the card's")).ok()
    });
}

/// The clock, if it runs.
#[inline]
pub(crate) fn running() -> Option<&'static Clock> {
    CLOCK.get()?.as_ref()
}

#[cfg(test)]
mod tests {
    use super::super::testgpu::Gpu;
    use super::*;
    use windows::core::Interface;

    /// Work of two queues at once counts for each of them, and once as work beside the other; a queue's own lists that overlap count once.
    #[test]
    fn work_beside_other_work_is_told_from_work_alone() {
        let span = |queue, from, to| Span { from, to, queue };
        let spans = vec![span(0, 100, 200), span(0, 190, 300), span(1, 150, 160), span(2, 155, 220), span(0, 400, 500), span(1, 290, 420), span(3, 600, 700)];
        assert_eq!(beside(spans), ([300, 140, 65, 100, 0, 0, 0, 0], 70 + 10 + 20));
        assert_eq!(beside(Vec::new()), ([0; CARDS], 0));
    }

    /// Each place that records work of ours gets a kind of its own, named by its file under `src` and its line, and above every number the recorder
    /// gives its own kinds (draws and dispatches of the title stay below `1 << 20`, the named kinds are 1 to 9).
    #[test]
    fn work_of_ours_is_named_by_where_it_is_recorded() {
        let here = std::panic::Location::caller();
        let there = std::panic::Location::caller();
        assert_ne!(ours_kind(here), ours_kind(there), "two lines, two kinds");
        assert_eq!(ours_kind(here), ours_kind(here));
        assert!(ours_kind(here) >= 1 << 63 && ours_kind(there) >= 1 << 63);
        let name = ours_name(here);
        assert!(name.starts_with("of our own: render/clock.rs:"), "{name}");
        assert_eq!(name, format!("of our own: render/clock.rs:{}", here.line()));
    }

    fn queue_totals(spans: &mut [Span]) -> [(u64, u64, u64); 2] {
        queue_times(spans, 1)
            .0
            .map(|q| (q.busy, q.last - q.first, q.lists))
    }

    #[test]
    fn queue_times_do_not_depend_on_when_the_lists_landed() {
        let span = |queue, from, to| Span { from, to, queue };
        for (mut spans, expected) in [
            ([span(1, 40, 50), span(2, 10, 20)], (20, 40, 2)),
            ([span(1, 20, 40), span(2, 10, 30)], (30, 30, 2)),
        ] {
            assert_eq!(queue_totals(&mut spans), [(0, 0, 0), expected]);
            spans.reverse();
            assert_eq!(queue_totals(&mut spans), [(0, 0, 0), expected]);
        }
        let spans = [span(1, 10, 20), span(2, 40, 50), span(7, 15, 30)];
        for order in [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            assert_eq!(
                queue_totals(&mut order.map(|i| spans[i])),
                [(0, 0, 0), (30, 40, 3)]
            );
        }
    }

    #[test]
    fn queue_times_count_overlaps_once_and_keep_all_the_lists() {
        let span = |queue, from, to| Span { from, to, queue };
        let mut spans = [
            span(7, 20, 30),
            span(0, 100, 110),
            span(1, 10, 20),
            span(2, 12, 15),
            span(1, 10, 20),
            span(0, 90, 100),
            span(3, 25, 35),
        ];
        let expected = [(20, 20, 2), (25, 25, 5)];
        assert_eq!(queue_totals(&mut spans), expected);
        spans.reverse();
        assert_eq!(queue_totals(&mut spans), expected);
    }

    #[test]
    fn empty_and_inverted_spans_do_not_add_work_to_the_queue() {
        let span = |queue, from, to| Span { from, to, queue };
        assert_eq!(queue_totals(&mut []), [(0, 0, 0); 2]);
        assert_eq!(
            queue_totals(&mut [span(2, 30, 20), span(1, 10, 5)]),
            [(0, 0, 0), (0, 0, 2)]
        );
        assert_eq!(
            queue_totals(&mut [span(2, 60, 50), span(2, 10, 10), span(7, 20, 30)]),
            [(0, 0, 0), (10, 20, 3)]
        );
        assert_eq!(
            queue_totals(&mut [span(0, u64::MAX - 2, u64::MAX), span(0, 0, 1)]),
            [(3, u64::MAX, 2), (0, 0, 0)]
        );
    }

    #[test]
    fn a_list_that_begins_while_the_card_is_kept_awake_is_seen() {
        let span = |queue, from, to| Span { from, to, queue };
        let spans = [span(0, 100, 200), span(0, 260, 400), span(2, 190, 300), span(1, 500, 600)];
        // (The first count ran beside the end of one list and over the beginning of another.)
        assert_eq!(against(&[[180, 250], [420, 440]], &spans), ([20, 0, 60, 0, 0, 0, 0, 0], 1, 60));
        assert_eq!(against(&[[590, 700]], &spans), ([0, 10, 0, 0, 0, 0, 0, 0], 0, 0));
    }

    #[test]
    fn the_card_waits_only_where_no_queue_works() {
        let span = |queue, from, to| Span { from, to, queue };
        // (Another queue fills the first gap; the next is 50 long; the last one is too short to count.)
        let mut spans = [span(0, 1000, 1100), span(0, 1200, 1300), span(1, 1050, 1250), span(2, 1350, 1400), span(0, 1409, 1500)];
        assert_eq!(idle(&mut spans, 10), (1, 50));
        assert_eq!(idle(&mut spans, 9), (2, 59));
        assert_eq!(idle(&mut [], 9), (0, 0));
    }

    /// Lists with work of two kinds: each has its time, the queue's is no more than from the first list's beginning to the last one's end, and a report
    /// begins anew.
    #[test]
    fn a_list_says_how_long_the_card_took_for_each_kind_of_work() {
        let Some(gpu) = Gpu::get() else { return };
        let clock = Clock::new(&gpu.device).expect("a clock");
        let bytes = 32 << 20;
        let made = |n: u8| super::super::testgpu::committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, [D3D12_RESOURCE_FLAG_NONE; 2][usize::from(n)]);
        let (from, to) = (made(0), made(1));
        for number in [3usize, 7] {
            let mut marks = Vec::new();
            gpu.run(|list| {
                let mut open = Open { list: list.cast().unwrap(), number, name: 0, marks: Vec::new(), crumbs: Vec::new(), behind: 0, leads: None, traces: false, touch: None, holds: Vec::new() };
                clock.mark(&mut open, 11, || "a large copy".into());
                // SAFETY: buffers of this size; nobody else uses them.
                unsafe { open.list.CopyBufferRegion(&to, 0, &from, 0, bytes) };
                clock.mark(&mut open, 11, || unreachable!("it is the same kind"));
                clock.mark(&mut open, 12, || "a small one".into());
                // SAFETY: as above.
                unsafe { open.list.CopyBufferRegion(&to, 0, &from, 0, 256) };
                clock.close(&mut open);
                marks = open.marks;
            });
            assert_eq!(marks, [11, 12]);
            clock.landed(0, number, &marks);
        }
        clock.landed(1, LISTS, &[11]);
        (0..2).for_each(|_| clock.frame());
        {
            let s = lock(&clock.sums);
            let (queues, _) = queue_times(&mut s.spans.clone(), 1);
            let (large, small, q) = (s.kinds[&(0, 11)], s.kinds[&(0, 12)], queues[0]);
            assert_eq!((large.1, small.1, q.lists, s.without), (2, 2, 2, 1));
            assert!(large.0 > small.0, "{large:?} {small:?}");
            assert!(q.busy >= large.0 && q.busy <= q.last - q.first, "{} of {}", q.busy, q.last - q.first);
        }
        let line = clock.line();
        assert!(line.contains("over 2 frames") && line.contains("a large copy") && line.contains("a small one"), "{line}");
        assert!(clock.line().contains("over 0 frames") && lock(&clock.sums).kinds.is_empty());
        let said = gpu.complaints();
        assert!(said.is_empty(), "{}", said.join(" | "));
    }
}
