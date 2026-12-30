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
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use super::recorder::Open;
use super::submit::CARDS;
use crate::d3d::err;

#[path = "clock_batch.rs"]
mod batch;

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
pub(crate) const RR_EVAL: u64 = 10;
pub(crate) const RR_TAIL: u64 = 11;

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
        RR_EVAL => "ray reconstruction evaluation",
        RR_TAIL => "after ray reconstruction",
        _ => "?",
    }
}

pub(crate) struct Clock {
    batch: Option<batch::Resolves>,
    heap: ID3D12QueryHeap,
    answers: ID3D12Resource,
    /// The answers, for the processor.
    seen: usize,
    /// Ticks of a millisecond.
    rate: f64,
    sums: Mutex<Sums>,
    names: Arc<Mutex<Names>>,
    /// For timelines: the names of lists that are closed, by their numbers.
    called: Box<[Mutex<Feed>]>,
    // A list number is exclusive until landed(). No extra commands on the GPU.
    after_word: Box<[AtomicBool]>,
    after_mapping: Box<[AtomicBool]>,
    /// Where timelines go, how many there are, and the lists of the next one.
    lined: Option<Timelines>,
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
    after_word: bool,
    after_mapping: bool,
}

/// Gaps between measured graphics lists adjacent to engine word waits. An
/// interval can include other dependencies, Present, FG or lack of work.
/// Do not attribute all of it to the fence. Ignore the first list of a window.
fn word_gaps(sorted: &[Span]) -> (u64, u64, u64) {
    boundary_gaps(sorted, |s| s.after_word)
}

fn boundary_gaps(sorted: &[Span], follows: impl Fn(&Span) -> bool) -> (u64, u64, u64) {
    let (mut last, mut count, mut total, mut peak) = (None, 0, 0, 0);
    for s in sorted.iter().filter(|s| s.queue == 0 && s.to > s.from) {
        if follows(s) && let Some(prev) = last {
            let gap = s.from.saturating_sub(prev);
            count += 1;
            total += gap;
            peak = peak.max(gap);
        }
        last = Some(s.to.max(last.unwrap_or(0)));
    }
    (count, total, peak)
}

/// A list of the timeline: its queue, its name (as in the notes of [`super::labels`]), where each kind of work began, and its end.
struct Lined {
    queue: usize,
    name: u64,
    kinds: Vec<u64>,
    at: Vec<u64>,
    feed: Feed,
}

/// CPU times in the tickhold domain. The record is indexed by the list's
/// query slot, which is not reused until landed(). No extra GPU timestamps.
#[derive(Clone, Copy, Default)]
struct Feed {
    name: u64,
    behind: u64,
    split: bool,
    closed: i64,
    posted: i64,
    taken: i64,
    acquired: i64,
    grouped: i64,
    flush: i64,
    mapped: i64,
    executed: i64,
    word: bool,
    mapping: bool,
    prefix: bool,
}

pub(super) fn stamp() -> i64 {
    super::tickhold::us(std::time::Instant::now())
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
    // idle() already sorted the spans. Completion order of counts is not
    // guaranteed. Skip expired spans but retain those crossing the new start.
    // A zero length span can still *begin* in a count, as in the old scan.
    let mut sorted;
    let spans = if spans.is_sorted_by_key(|s| s.from) {
        spans
    } else {
        sorted = spans.to_vec();
        sorted.sort_unstable_by_key(|s| s.from);
        &sorted
    };
    let mut windows = counts.to_vec();
    windows.sort_unstable_by_key(|c| c[0]);
    let mut first = 0;
    let (mut at_once, mut began, mut longest) = ([0; CARDS], 0, 0);
    for [from, to] in windows {
        while let Some(s) = spans.get(first) && s.from < from && s.to <= from {
            first += 1;
        }
        for s in spans[first..].iter().take_while(|s| s.from < to) {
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
    seen: bool,
}

impl Queue {
    fn add(&mut self, from: u64, to: u64) {
        self.lists += 1;
        if to < from {
            return;
        }
        if !self.seen {
            self.first = from;
            self.seen = true;
        }
        self.busy += to.saturating_sub(from.max(self.last));
        self.last = self.last.max(to);
    }
}

/// Per-group work, coverage across queues and gaps. As in `beside`, timestamps must be comparable.
fn queue_times(spans: &mut [Span], least: u64) -> ([Queue; 2], Queue, (u64, u64)) {
    // Completion order can differ across queues. Counting gaps already sorts the spans.
    let gaps = idle(spans, least);
    let mut groups = [Queue::default(); 2];
    let mut all = Queue::default();
    for &Span { from, to, queue, .. } in spans.iter() {
        groups[usize::from(queue != 0)].add(from, to);
        // Empty lists count in their own queue but cannot extend measured coverage.
        if to > from {
            all.add(from, to);
        }
    }
    (groups, all, gaps)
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
            let names = Arc::default();
            let writer = lined(rate, &names);
            Ok(Clock { batch: None, heap, answers, seen: seen as usize, rate, sums: Mutex::default(), names,
                after_mapping: (0..LISTS).map(|_| AtomicBool::new(false)).collect(),
                called: (0..if writer.is_some() { LISTS } else { 0 }).map(|_| Mutex::default()).collect(),
                after_word: (0..LISTS).map(|_| AtomicBool::new(false)).collect(), lined: writer })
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
        lock(&self.names).entry(kind).or_insert_with(|| name().into());
    }

    /// The list is closed next.
    pub(crate) fn close(&self, open: &mut Open) {
        if open.marks.is_empty() {
            return;
        }
        if let Some(slot) = self.called.get(open.number) {
            *lock(slot) = Feed { name: open.name, behind: open.behind, split: open.leads.is_some(), closed: stamp(), ..Default::default() };
        }
        let first = (open.number * MARKS) as u32;
        let count = open.marks.len() as u32;
        // SAFETY: as above; the answers have a place for each.
        unsafe {
            open.list.EndQuery(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first + count);
            if self.batch.is_none() || open.list.GetType() != D3D12_COMMAND_LIST_TYPE_DIRECT {
                open.list.ResolveQueryData(&self.heap, D3D12_QUERY_TYPE_TIMESTAMP, first, count + 1, &self.answers, u64::from(first) * 8);
            }
        }
    }

    pub(super) fn posted(&self, number: usize) {
        if let Some(slot) = self.called.get(number) {
            lock(slot).posted = stamp();
        }
    }

    pub(super) fn grouped(&self, number: usize, taken: i64, acquired: i64) {
        if let Some(slot) = self.called.get(number) {
            let mut slot = lock(slot);
            slot.taken = taken;
            slot.acquired = acquired;
            slot.grouped = stamp();
        }
    }

    pub(super) fn flushed(&self, group: &[(usize, Vec<u64>)], flush: i64, mapped: i64, executed: i64, prefix: bool) {
        for (number, marks) in group {
            if !marks.is_empty() && let Some(slot) = self.called.get(*number) {
                let mut slot = lock(slot);
                slot.flush = flush;
                slot.mapped = mapped;
                slot.executed = executed;
                slot.prefix = prefix;
            }
        }
    }

    pub(crate) fn following_word(&self, number: usize) {
        if let Some(flag) = self.after_word.get(number) {
            flag.store(true, Ordering::Release);
        }
    }

    pub(crate) fn following_mapping(&self, number: usize) {
        if let Some(flag) = self.after_mapping.get(number) {
            flag.store(true, Ordering::Release);
        }
    }

    /// The card is through with list `number`, which ran on its queue `which` behind those that were told of before.
    pub(crate) fn landed(&self, which: usize, number: usize, marks: &[u64]) {
        if let Some(batch) = &self.batch {
            batch.retire(number);
        }
        let queue = usize::from(which != 0);
        let after_word = self.after_word.get(number).is_some_and(|flag| flag.swap(false, Ordering::AcqRel));
        let after_mapping = self.after_mapping.get(number).is_some_and(|flag| flag.swap(false, Ordering::AcqRel));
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
        s.spans.push(Span { from, to, queue: which, after_word, after_mapping });
        if let Some(writer) = &self.lined {
            let lists = &mut lock(&writer.pending).1;
            if lists.len() == LINED {
                lists.pop_front();
            }
            let mut feed = std::mem::take(&mut *lock(&self.called[number]));
            feed.word = after_word;
            feed.mapping = after_mapping;
            lists.push_back(Lined { queue: which, name: feed.name, kinds: marks.to_vec(), at: at.to_vec(), feed });
        }
    }

    /// What keeps the card awake ran from then until then.
    pub(crate) fn counted(&self, ran: [u64; 2]) {
        lock(&self.sums).counts.push(ran);
        if let Some(writer) = &self.lined {
            lock(&self.names).entry(AWAKE).or_insert_with(|| "keeps the card awake".into());
            let lists = &mut lock(&writer.pending).1;
            if lists.len() == LINED {
                lists.pop_front();
            }
            lists.push_back(Lined { queue: CARDS, name: 0, kinds: vec![AWAKE], at: ran.to_vec(), feed: Feed::default() });
        }
    }

    pub(crate) fn frame(&self) {
        lock(&self.sums).frames += 1;
    }

    /// The time since the last report, per frame.
    pub(crate) fn line(&self) -> String {
        if let Some(writer) = &self.lined {
            match writer.publish() {
                Ok(()) => {}
                Err(TrySendError::Full((n, _))) => tracing::warn!("PC renderer: timeline {n} skipped, writer busy"),
                Err(TrySendError::Disconnected((n, _))) => tracing::warn!("PC renderer: timeline {n} skipped, writer stopped"),
            }
        }
        let mut s = std::mem::take(&mut *lock(&self.sums));
        let frames = s.frames.max(1) as f64;
        let ms = |ticks: u64| ticks as f64 / self.rate / frames;
        let mut text = format!("the card's time per frame over {} frames ({} lists had no clock):", s.frames, s.without);
        if let Some(batch) = &self.batch {
            let (groups, lists, skipped) = batch.counts();
            text.push_str(&format!(" direct resolves groups={groups} measured={lists} dropped={skipped};"));
        }
        let (queues, all, (times, ticks)) = queue_times(&mut s.spans, self.rate as u64);
        let (edges, gap, peak) = word_gaps(&s.spans);
        text.push_str(&format!(" graphics gaps at {edges} word boundaries: {:.3} ms/frame, peak {:.3} ms;", ms(gap), peak as f64 / self.rate));
        // A mapping wait and a word wait may precede the same list. Never add
        // the two totals. Neither one measures the duration of a fence itself.
        let (mapped, gaps, top) = boundary_gaps(&s.spans, |s| s.after_mapping);
        let (_, shared, _) = boundary_gaps(&s.spans, |s| s.after_mapping && s.after_word);
        text.push_str(&format!(" graphics gaps at {mapped} mapping boundaries: {:.3} ms/frame, peak {:.3} ms, also word {:.3} ms/frame;", ms(gaps), top as f64 / self.rate, ms(shared)));
        let span = all.last - all.first;
        let covered = 100.0 * all.busy as f64 / span.max(1) as f64;
        text.push_str(&format!(" timestamped lists cover {covered:.2}% of their span, {:.3} ms/frame uncovered;", ms(span - all.busy)));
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
            // Only take references to the few displayed names under the
            // recorders' lock. Sorting and formatting never hold it.
            let mut selected = Vec::with_capacity(shown);
            {
                let names = lock(&self.names);
                selected.extend(kinds[..shown].iter().map(|(_, _, kind)| names.get(kind).cloned()));
            }
            for ((ticks, count, _), name) in kinds[..shown].iter().zip(selected) {
                let name = name.as_deref().unwrap_or("?");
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

type Names = HashMap<u64, Arc<str>>;
type Snapshot = (u32, VecDeque<Lined>);

struct Timelines {
    pending: Mutex<Snapshot>,
    output: SyncSender<Snapshot>,
}

impl Timelines {
    fn new() -> (Self, mpsc::Receiver<Snapshot>) {
        // At most one pending file in addition to the one being written.
        let (output, receiver) = mpsc::sync_channel(1);
        (Self { pending: Mutex::new((0, VecDeque::with_capacity(LINED))), output }, receiver)
    }

    fn publish(&self) -> Result<(), TrySendError<Snapshot>> {
        let mut batch = VecDeque::with_capacity(LINED);
        let n = {
            let mut pending = lock(&self.pending);
            pending.0 += 1;
            std::mem::swap(&mut pending.1, &mut batch);
            pending.0
        };
        // A slow drive must never hold up the next frame. Preserve the report
        // number even on a drop, so later snapshots still match their reports.
        self.output.try_send((n, batch))
    }
}

/// One line per list, in timestamp order. List data are owned CPU copies,
/// and the append-only name registry carries no device or mapped resources.
fn timeline(out: &mut impl Write, mut lists: VecDeque<Lined>, rate: f64, registry: &Mutex<Names>, known: &mut Names) -> std::io::Result<()> {
    lists.make_contiguous().sort_by_key(|l| l.at[0]);
    let first = lists.front().map_or(0, |l| l.at[0]);
    let us = |t: u64| t.saturating_sub(first) as f64 * 1000.0 / rate;
    for l in lists {
        let end = l.at[l.kinds.len()];
        write!(out, "{} {:.1} {:.1} {:.1} #{}", l.queue, us(l.at[0]), us(end), us(end) - us(l.at[0]), l.name)?;
        let f = l.feed;
        if f.closed != 0 && l.queue == 0 {
            write!(out, " cpu_us={},{},{},{},{},{},{},{} behind={} split={} word={} mapping={} prefix={}",
                f.closed, f.posted, f.taken, f.acquired, f.grouped, f.flush, f.mapped, f.executed,
                f.behind, f.split as u8, f.word as u8, f.mapping as u8, f.prefix as u8)?;
        }
        for (i, &kind) in l.kinds.iter().enumerate() {
            // Read each new name once. Never hold the registry during I/O.
            let name = known.entry(kind).or_insert_with(|| lock(registry).get(&kind).cloned().unwrap_or_else(|| "?".into()));
            write!(out, " | {:.1} {}", us(l.at[i + 1]) - us(l.at[i]), name)?;
        }
        writeln!(out)?;
    }
    out.flush()
}

/// `LARP_PC_RENDER_TIMELINE=<folder>`: see the module. Both trace profiles
/// use this path. Without a timeline request no worker or channel is created.
fn lined(rate: f64, names: &Arc<Mutex<Names>>) -> Option<Timelines> {
    let folder = PathBuf::from(std::env::var_os("LARP_PC_RENDER_TIMELINE").filter(|f| !f.is_empty())?);
    if let Err(e) = std::fs::create_dir_all(&folder) {
        tracing::warn!("PC renderer: no timelines in {}: {e}", folder.display());
        return None;
    }
    let (writer, receiver) = Timelines::new();
    let registry = Arc::clone(names);
    let run = move || {
        let mut known = Names::new();
        for (n, lists) in receiver {
            let path = folder.join(format!("timeline-{n}.txt"));
            let result = std::fs::File::create(&path).and_then(|file| timeline(&mut BufWriter::new(file), lists, rate, &registry, &mut known));
            if let Err(e) = result {
                tracing::warn!("PC renderer: no timeline in {}: {e}", path.display());
            }
        }
    };
    match std::thread::Builder::new().name("pc-timeline".into()).spawn(run) {
        Ok(_) => Some(writer),
        Err(e) => {
            tracing::warn!("PC renderer: no timeline writer: {e}");
            None
        }
    }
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
        let mut clock = Clock::new(device).inspect_err(|why| tracing::warn!(why, "PC renderer: no clock of the card's")).ok()?;
        if std::env::var("LARP_PC_TRACE_BATCH").is_ok_and(|s| s.trim() == "1") {
            clock.batch = Some(batch::Resolves::new(device));
            tracing::info!("PC renderer: resolve direct timestamps at the end of each ExecuteCommandLists group");
        }
        Some(clock)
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

    #[test]
    fn timeline_snapshots_do_not_block_or_mix_reports_when_writer_lags() {
        let (writer, receiver) = Timelines::new();
        let list = |name, queue, start| Lined { queue, name, kinds: vec![HOME], at: vec![start, start + 5], feed: Feed::default() };
        lock(&writer.pending).1.extend([list(7, 0, 110), list(3, 1, 100)]);
        assert!(writer.publish().is_ok());
        lock(&writer.pending).1.push_back(list(9, 0, 300));
        assert!(matches!(writer.publish(), Err(TrySendError::Full((2, _)))));
        let (n, lists) = receiver.try_recv().unwrap();
        assert_eq!(n, 1);
        let mut bytes = Vec::new();
        let registry = Mutex::new(Names::from([(HOME, "home".into())]));
        let mut known = Names::new();
        timeline(&mut bytes, lists, 1000., &registry, &mut known).unwrap();
        assert_eq!(bytes.as_slice(), b"1 0.0 5.0 5.0 #3 | 5.0 home\n0 10.0 15.0 5.0 #7 | 5.0 home\n");
        lock(&writer.pending).1.push_back(list(11, 0, 400));
        assert!(writer.publish().is_ok());
        let (n, lists) = receiver.try_recv().unwrap();
        assert_eq!((n, lists.len(), lists[0].name), (3, 1, 11));
        drop(receiver);
        assert!(matches!(writer.publish(), Err(TrySendError::Disconnected((4, _)))));
    }

    #[test]
    fn word_boundaries_exclude_other_queues_and_first_list() {
        let span = |from, to, queue, after_word| Span { from, to, queue, after_word, after_mapping: false };
        let spans = [span(10, 15, 0, true), span(14, 35, 1, true), span(20, 25, 0, true),
            span(24, 27, 0, true), span(60, 75, 0, false), span(82, 88, 0, true)];
        assert_eq!(word_gaps(&spans), (3, 12, 7));
        let mut mixed = spans;
        for i in [1, 2, 4] {
            mixed[i].after_mapping = true;
        }
        assert_eq!(boundary_gaps(&mixed, |s| s.after_mapping), (2, 38, 33));
        assert_eq!(boundary_gaps(&mixed, |s| s.after_mapping && s.after_word), (1, 5, 5));
    }

    #[test]
    fn coverage_merges_out_of_order_compute_and_nested_spans() {
        let span = |queue, from, to| Span { from, to, queue, after_word: false, after_mapping: false };
        let mut spans = [span(2, 60, 90), span(1, 10, 70), span(0, 40, 50), span(0, 100, 110)];
        let ([graphics, others], all, gaps) = queue_times(&mut spans, 1);
        assert_eq!(gaps, (1, 10));
        assert_eq!((graphics.busy, others.busy, all.busy), (20, 80, 90));
        assert_eq!(all.last - all.first - all.busy, 10);
        assert_eq!(queue_times(&mut [], 1).1.busy, 0);
    }

    /// Work of two queues at once counts for each of them, and once as work beside the other; a queue's own lists that overlap count once.
    #[test]
    fn work_beside_other_work_is_told_from_work_alone() {
        let span = |queue, from, to| Span { from, to, queue, after_word: false, after_mapping: false };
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
        let span = |queue, from, to| Span { from, to, queue, after_word: false, after_mapping: false };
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
        let span = |queue, from, to| Span { from, to, queue, after_word: false, after_mapping: false };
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
        let span = |queue, from, to| Span { from, to, queue, after_word: false, after_mapping: false };
        let (_, all, _) = queue_times(&mut [span(1, 1, 1), span(0, 3, 2), span(2, 8, 10), span(0, 99, 99)], 1);
        assert_eq!((all.first, all.last, all.busy), (8, 10, 2));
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
    fn feed_timeline_keeps_cpu_and_boundary_data_next_to_the_list() {
        let feed = Feed { name: 7, behind: 3, closed: 10, posted: 11, taken: 19, acquired: 20, grouped: 22,
            flush: 37, mapped: 45, executed: 48, mapping: true, prefix: true, ..Feed::default() };
        let lists = VecDeque::from([Lined { queue: 0, name: feed.name, kinds: vec![HOME], at: vec![14, 17], feed }]);
        let mut bytes = vec![];
        let registry = Mutex::new(Names::from([(HOME, "home".into())]));
        timeline(&mut bytes, lists, 1000., &registry, &mut Names::new()).unwrap();
        assert_eq!(bytes, b"0 0.0 3.0 3.0 #7 cpu_us=10,11,19,20,22,37,45,48 behind=3 split=0 word=0 mapping=1 prefix=1 | 3.0 home\n");
    }

    fn naive(counts: &[[u64; 2]], spans: &[Span]) -> ([u64; CARDS], usize, u64) {
        let (mut sums, mut began, mut longest) = ([0; CARDS], 0, 0);
        for &[a,b] in counts {
            for s in spans {
                sums[s.queue] += s.to.min(b).saturating_sub(s.from.max(a));
                if (a..b).contains(&s.from) {
                    began += 1;
                    longest = longest.max(b - s.from);
                }
            }
        }
        (sums, began, longest)
    }

    #[test]
    fn feed_overlap_matches_full_scan_on_nested_and_shuffled_events() {
        let mut spans = Vec::new();
        let mut windows = Vec::new();
        for i in 0..250u64 {
            let from = (37 * i) % 97;
            spans.push(Span { from, to: from + i % 47, queue: i as usize % CARDS, after_word: false, after_mapping: false });
            let t = (179 * i) % 197;
            windows.push([t, t + (i % 41)]);
            if i % 23 == 0 {
                assert_eq!(against(&windows, &spans), naive(&windows, &spans));
            }
        }
        spans.sort_by_key(|s| s.from);
        assert_eq!(against(&windows, &spans), naive(&windows, &spans));
        assert_eq!(against(&[], &spans), ([0; CARDS], 0, 0));
    }

    #[test]
    #[ignore = "CPU microbenchmark, 300-frame report"]
    fn bench_feed_overlap() {
        use std::{hint::black_box, time::Instant};
        let spans: Vec<_> = (0..33000u64).map(|i| Span {
            from: i * 178, to: i * 178 + 1 + (i * 13 % 368),
            queue: i as usize % 5, after_mapping: false, after_word: false,
        }).collect();
        let counts: Vec<_> = (0..966u64).map(|i| [i*6100, i*6100 + 420]).collect();
        let expected = naive(&counts, &spans);
        let mut ns = [Vec::new(), Vec::new()];
        for rep in 0..12 {
            for i in [rep%2, 1-rep%2] {
                let begin = Instant::now();
                let value = if i == 0 { naive(black_box(&counts), black_box(&spans)) } else { against(black_box(&counts), black_box(&spans)) };
                let elapsed = begin.elapsed().as_nanos();
                assert_eq!(value, expected);
                if rep > 0 { ns[i].push(elapsed); }
            }
        }
        let [a,b] = ns.map(|mut times| { times.sort_unstable(); times[5] });
        eprintln!("feed_overlap lists=33000 counts=966 n=11 old_ns={a} new_ns={b}");
    }

    #[test]
    fn a_list_that_begins_while_the_card_is_kept_awake_is_seen() {
        let span = |queue, from, to| Span { from, to, queue, after_word: false, after_mapping: false };
        let spans = [span(0, 100, 200), span(0, 260, 400), span(2, 190, 300), span(1, 500, 600)];
        // (The first count ran beside the end of one list and over the beginning of another.)
        assert_eq!(against(&[[180, 250], [420, 440]], &spans), ([20, 0, 60, 0, 0, 0, 0, 0], 1, 60));
        assert_eq!(against(&[[590, 700]], &spans), ([0, 10, 0, 0, 0, 0, 0, 0], 0, 0));
    }

    #[test]
    fn the_card_waits_only_where_no_queue_works() {
        let span = |queue, from, to| Span { from, to, queue, after_word: false, after_mapping: false };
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
            let (queues, _, _) = queue_times(&mut s.spans.clone(), 1);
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
