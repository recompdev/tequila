//! The pipelines of the engine's pipeline objects ([`super::pipelines`] has them by description).
//!
//! The engine draws with an object of its device's; what it described when it created the object was written down then
//! ([`super::device::described`]). An object's address is used again when it is gone, so the description decides: another one at the same address
//! is another pipeline.
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN;

use super::ahead::{Drawn, Wanted, may_fade};
use super::created;
use super::desc::Pipeline;
use super::fast::Map;
use super::light;
use super::list_bias;
use super::objects;
use super::pipelines::{KEPT, Made, Missing, Pipelines};
use super::slow::{self, On};

/// After so many turns what was drawn with in them is written down ([`Drawn::lately`]).
const LATELY: u32 = 120;

/// Read at startup, never from a recording job.
pub(crate) fn state_scan() -> bool {
    super::dlss_inputs::says("LARP_PC_STATE_SCAN")
}

/// Default shared per-frame wait budget (ms) for in-world graphics pipelines (`LARP_PIPELINE_WAIT_MS`).
pub(super) const DEFAULT_PIPELINE_WAIT_MS: u64 = 8;

/// Parses `LARP_PIPELINE_WAIT_MS`: unset/empty defaults to [`DEFAULT_PIPELINE_WAIT_MS`],
/// `0`/`off`/`false`/`no` disables the budget (blocking up to the full wait as before).
pub(super) fn pipeline_wait_budget_of(raw: Option<&str>) -> Option<Duration> {
    let ms = match raw.map(|s| s.trim().to_ascii_lowercase()) {
        None => DEFAULT_PIPELINE_WAIT_MS,
        Some(ref s) if s.is_empty() => DEFAULT_PIPELINE_WAIT_MS,
        Some(ref s) if matches!(s.as_str(), "0" | "off" | "false" | "no") => 0,
        Some(ref s) => s.parse::<u64>().unwrap_or(DEFAULT_PIPELINE_WAIT_MS),
    };
    (ms > 0).then(|| Duration::from_millis(ms))
}

/// `LARP_PIPELINE_WAIT_MS`: per-frame wait budget in milliseconds for in-world graphics pipelines (default `8`; `0` = block as before).
/// When a mid-game graphics pipeline compile exceeds this budget, its draw is deferred until a later frame instead of stalling the frame,
/// if it is one that comes again with each frame ([`super::no_drop_once`]).
pub(super) fn pipeline_wait_budget() -> Option<Duration> {
    pipeline_wait_budget_of(std::env::var("LARP_PIPELINE_WAIT_MS").ok().as_deref())
}

struct FrameBudget {
    frame: u64,
    spent: Duration,
}

impl Default for FrameBudget {
    fn default() -> Self {
        Self { frame: u64::MAX, spent: Duration::ZERO }
    }
}

/// Shared per-frame wait budget across all recording threads (modeled on Darner's `run_with_frame_budget`).
/// Fast wakes refund unused time so other draws in the same frame share the remaining budget.
struct WaitBudget {
    limit: Option<Duration>,
    state: Mutex<FrameBudget>,
    /// Draws the engine may make only once do not go by it ([`super::no_drop_once`]).
    keeps_once: bool,
}

impl WaitBudget {
    fn new(limit: Option<Duration>) -> Self {
        Self { limit, state: Mutex::new(FrameBudget::default()), keeps_once: limit.is_some() && super::no_drop_once::on() }
    }

    /// Whether a draw with this pipeline may be left out when the budget is spent.
    fn is_for(&self, of: &Pipeline) -> bool {
        !self.keeps_once || super::no_drop_once::comes_again(of)
    }

    fn limit(&self) -> Option<Duration> {
        self.limit
    }

    fn take<R>(&self, frame: u64, wait_fn: impl FnOnce(Duration) -> R) -> Option<R> {
        let limit = self.limit?;
        let left = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.frame != frame {
                state.frame = frame;
                state.spent = Duration::ZERO;
            }
            let left = limit.saturating_sub(state.spent);
            state.spent = state.spent.saturating_add(left);
            left
        };
        if left.is_zero() {
            return None;
        }
        let began = Instant::now();
        let out = wait_fn(left);
        let refund = left.saturating_sub(began.elapsed().min(left));
        if !refund.is_zero() {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.frame == frame {
                state.spent = state.spent.saturating_sub(refund);
            }
        }
        Some(out)
    }
}

/// Only in-world graphics pipelines use the bounded wait budget. Compute pipelines and
/// pre-world startup draws wait in full so one-time initialization is never dropped.
/// (Nor do all graphics pipelines in the world: [`WaitBudget::is_for`].)
fn should_budget_wait(is_compute: bool, world_drawn: bool, has_budget: bool) -> bool {
    !is_compute && world_drawn && has_budget
}

/// A PC of the kind on which the fewest states stay ([`super::pipelines::kept_with`]).
fn small_pc() -> bool {
    static SMALL: OnceLock<bool> = OnceLock::new();
    *SMALL.get_or_init(|| super::pipelines::kept_with(super::pipelines::memory_here()) == KEPT)
}

/// What the engine's object stands for.
pub(crate) struct Program {
    of: Pipeline,
    /// The engine's words for it.
    words: Arc<[u8]>,
    /// As drawn as a rule, and the form that leaves out pixels of each four ([`super::engine::quad_pixels`]).
    whole: Arc<Made>,
    quad: OnceLock<Arc<Made>>,
    hair: OnceLock<Option<Arc<Made>>>,
    no_depth: OnceLock<Box<Program>>,
    pub(crate) samples: u32,
    pub(crate) sample_mask: u32,
    /// Which of the passes a player can leave out it is of ([`light::part_of`]).
    light: u8,
    /// Its depth bias, where the list is to set that ([`list_bias`]).
    pub(super) bias: Option<list_bias::Bias>,
    /// What of ours follows it while rays find nothing.
    pub(crate) role: Option<super::recorder::estimate::Role>,
}

#[path = "../journal/taps/programs.rs"]
mod tap;

/// The form for draws while no depth buffer is bound ([`Programs::for_targets`]). None: it has no other than its own.
pub(super) fn without_depth(of: &Pipeline) -> Option<Pipeline> {
    let mut g = of.graphics.clone().filter(|g| g.depth_format != DXGI_FORMAT_UNKNOWN)?;
    g.depth_format = DXGI_FORMAT_UNKNOWN;
    g.depth.DepthEnable = false.into();
    g.depth.StencilEnable = false.into();
    g.depth.DepthBoundsTestEnable = false.into();
    Some(Pipeline { graphics: Some(g), ..of.clone() })
}

/// The words the engine described an object with.
pub(crate) type Describe = Box<dyn Fn(usize) -> Option<Arc<[u8]>> + Send + Sync>;

type Known = (Arc<[u8]>, Option<Arc<Program>>);

// Keep the eight-way MRU search bounded. With one set a loop over nine
// programs takes the shared index lock on every switch. Split that index too,
// so misses on unrelated objects need not contend on the same reader count.
const SET_BITS: u32 = 3;
// Keep the shared index at eight shards. A recorder can cycle through more
// than 64 programs across lists. Split each local set four ways so these
// switches don't repeatedly take the shard lock and clone both shared Arcs.
const RECENT_BITS: u32 = SET_BITS + 2;

fn object_sets<T: Default>(count: usize) -> Box<[T]> {
    std::iter::repeat_with(T::default).take(count).collect()
}

#[inline]
fn object_set(object: usize, count: usize) -> usize {
    // High bits of a product spread even regularly spaced, aligned addresses.
    let bits = if count == 1 << RECENT_BITS { RECENT_BITS } else { SET_BITS };
    (object.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (usize::BITS - bits)) & (count - 1)
}

#[derive(Default)]
#[repr(align(64))]
struct Shard(RwLock<Map<usize, Known>>);

/// A recorder never outlives its renderer. API addresses are recycled, so a hit
/// counts only while no object was freed since its description was looked at
/// ([`objects::freed`]). Otherwise look again. The description comes as another
/// count of an Arc all recording threads share, too much for each draw.
pub(super) struct Recent {
    sets: Box<[[Option<Seen>; 8]]>,
}

impl Default for Recent {
    fn default() -> Self {
        static FAST: OnceLock<bool> = OnceLock::new();
        let fast = *FAST.get_or_init(|| super::dlss_inputs::says("LARP_PC_PSO_FAST_OPT"));
        Self::new(super::pipelines::cache_opt(), fast)
    }
}

struct Seen {
    object: usize,
    /// What [`objects::freed`] said before the description was looked at.
    freed: u64,
    program: Arc<Program>,
}

impl Recent {
    fn new(optimized: bool, fast: bool) -> Self {
        let count = match (optimized, fast) {
            (false, _) => 1,
            (true, false) => 1 << SET_BITS,
            (true, true) => 1 << RECENT_BITS,
        };
        Self { sets: object_sets(count) }
    }

    #[inline]
    pub(super) fn get(&mut self, programs: &Programs, object: usize) -> Option<&Arc<Program>> {
        self.get_at(programs, object, objects::freed())
    }

    #[inline]
    fn get_at(&mut self, programs: &Programs, object: usize, freed: u64) -> Option<&Arc<Program>> {
        let bucket = object_set(object, self.sets.len());
        let set = &mut self.sets[bucket];
        let index = set.iter().position(|entry| entry.as_ref().is_some_and(|s| s.object == object));
        let i = index.unwrap_or(set.len() - 1);
        let seen = index.and_then(|i| set[i].as_mut());
        if seen.as_ref().is_none_or(|s| s.freed != freed) {
            let words = (programs.describe)(object)?;
            match seen {
                Some(s) if Arc::ptr_eq(&s.program.words, &words) => s.freed = freed,
                _ => set[i] = Some(Seen { object, freed, program: programs.described(object, words)? }),
            }
        }
        if i != 0 {
            set[..=i].rotate_right(1);
        }
        set[0].as_ref().map(|s| &s.program)
    }
}

pub(crate) struct Programs {
    pub(crate) pipelines: Pipelines,
    describe: Describe,
    by_object: Box<[Shard]>,
    /// Compute programs in another form than the engine's own, by hash and form ([`super::raw`], [`super::raw_shadows`]).
    seconds: Map<(u64, u8), (Pipeline, Arc<Made>)>,
    /// Draws wait this long for a pipeline that is not made yet; then they are left out.
    wait: Duration,
    /// Shared per-frame wait budget for in-world graphics pipelines (`LARP_PIPELINE_WAIT_MS`).
    wait_budget: WaitBudget,
    /// The list of what is drawn with, for the next start.
    drawn: Option<Drawn>,
    /// Who hears what nobody ever drew with ([`Self::follow`]).
    news: OnceLock<Sender<Pipeline>>,
    pub(crate) counts: Counts,
    failed: Mutex<Vec<String>>,
}

#[derive(Default)]
pub(crate) struct Counts {
    objects: AtomicU64,
    /// Objects nobody described, or whose description says something new.
    unknown: AtomicU64,
    /// Draws and dispatches left out because their pipeline was not there yet, and because there never will be one.
    pub(crate) late: AtomicU64,
    /// In-world graphics draws deferred because the frame's pipeline wait budget expired.
    pub(crate) deferred: AtomicU64,
    /// Draws that waited for longer than that budget because they may be made only once.
    kept: AtomicU64,
    /// Those of them that were left out all the same: the driver did not come back.
    lost: AtomicU64,
    pub(crate) without: AtomicU64,
    waited_us: AtomicU64,
    /// Pipelines nobody drew with that were taken from disk because of what stands beside them ([`super::kin`]).
    guesses: AtomicU64,
    /// Threads whose draw waits now.
    standing: AtomicU64,
}

fn fine_candidate(of: &Pipeline, quad: bool) -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    !quad && (of.vertex == Some(super::pack::STRANDS) || of.pixel == Some(super::pack::HAIR_BLUR))
        && of.form == 0 && *ENABLED.get_or_init(|| super::dlss_inputs::says("LARP_PC_RENDER_HAIR"))
}

impl Program {
    /// Its programs' hashes: compute, vertex, pixel.
    pub(super) fn hashes(&self) -> [Option<u64>; 3] {
        [self.of.compute, self.of.vertex, self.of.pixel]
    }

    /// Its mesh program's hash.
    pub(super) fn mesh(&self) -> Option<u64> {
        self.of.mesh
    }

    /// Whether that is its pipeline as it is drawn as a rule.
    pub(super) fn is_usual(&self, made: &Made) -> bool {
        std::ptr::eq(&*self.whole, made)
    }

    /// Its programs' hashes, for people.
    pub(crate) fn names(&self) -> String {
        let of = &self.of;
        let mut names: Vec<String> = Vec::new();
        for (stage, hash) in [("cs", of.compute), ("ms", of.mesh), ("vs", of.vertex), ("ps", of.pixel)] {
            names.extend(hash.map(|h| format!("{stage}={h:016x}")));
        }
        names.join(" ")
    }
}

impl Programs {
    pub(crate) fn new(pipelines: Pipelines, describe: Describe, wait: Duration) -> Programs {
        Self::with_cache(pipelines, describe, wait, super::pipelines::cache_opt())
    }

    fn with_cache(pipelines: Pipelines, describe: Describe, wait: Duration, optimized: bool) -> Programs {
        let by_object = object_sets(if optimized { 1 << SET_BITS } else { 1 });
        Programs { pipelines, describe, by_object, seconds: Map::default(), wait, wait_budget: WaitBudget::new(None), drawn: None, news: OnceLock::new(), counts: Counts::default(), failed: Mutex::default() }
    }

    /// Sets the shared per-frame wait budget for in-world graphics pipelines (`None` blocks up to `wait` as before).
    pub(crate) fn with_wait_budget(mut self, limit: Option<Duration>) -> Programs {
        self.wait_budget = WaitBudget::new(limit);
        self
    }

    /// Writes down from now on what is drawn with.
    pub(crate) fn noted_in(self, drawn: Option<Drawn>) -> Programs {
        Programs { drawn, ..self }
    }

    /// Has these compute programs in these forms besides, by hash and form: they are made from here on.
    pub(crate) fn with_seconds(mut self, all: &[(u64, u8)]) -> Programs {
        self.seconds = all
            .iter()
            .map(|&(hash, form)| {
                let of = Pipeline::compute(hash, form);
                let made = self.pipelines.prepare(&of, false);
                ((hash, form), (of, made))
            })
            .collect();
        self
    }

    /// The pipeline of one of those, if it is there now. (Nobody waits for it: there is the usual form.)
    pub(super) fn second(&self, hash: u64, form: u8) -> Option<&Arc<Made>> {
        let (of, made) = self.seconds.get(&(hash, form))?;
        if self.pipelines.want(made) {
            return Some(made);
        }
        match made.failed() {
            Some(why) => self.say(why),
            // (It may have gone because nobody wanted it for long.)
            None => self.pipelines.request_again(made, of, false),
        }
        None
    }

    /// The pipeline of a draw with the title's own programs where the usual ones are ours, if it is there now ([`super::recorder::prove`]).
    pub(super) fn titles(&self, p: &Program) -> Option<Arc<Made>> {
        let made = self.pipelines.get(&Pipeline { form: super::pack::TITLES, ..p.of.clone() }, false);
        if let Some(why) = made.failed() {
            self.say(why);
        }
        self.pipelines.want(&made).then_some(made)
    }

    /// Makes what was drawn with in earlier runs, the first of `before` first, and leaves room for what is new. (Behind what a draw waits for.)
    /// `there`: so many were asked for this way already. Returned: how many are now.
    pub(crate) fn ahead(&self, before: &[Wanted], there: usize) -> usize {
        // The first list is in order of last use. often_split filters the following
        // lists against it before start takes their prefixes by the returned count.
        if there == 0 {
            let scan = super::ahead::StateScan::for_device(&self.pipelines);
            scan.begin_preload();
            if scan == super::ahead::StateScan::Listed {
                let mut first = scan.first_shadow();
                let states: Vec<_> = before.iter().filter(|of| first(of)).collect();
                let room = preload_room(self.pipelines.most(), there, before.len(), states.len());
                return self.ask_ahead(states.into_iter(), there, room);
            }
        }
        let room = preload_room(self.pipelines.most(), there, before.len(), before.len());
        self.ask_ahead(before.iter(), there, room)
    }

    fn ask_ahead<'a>(&self, before: impl ExactSizeIterator<Item = &'a Wanted>, there: usize, room: usize) -> usize {
        let mut asked = 0;
        let all = before.len().min(room);
        for (of, quad) in before.take(room) {
            super::preload::will_come(all - asked);
            // (What the least room holds comes in any case, the rest only as long as the PC has the memory.)
            if there + asked >= KEPT * 3 / 4 && asked.is_multiple_of(32) && !self.memory_for_more() {
                break;
            }
            drop(self.pipelines.prepare(of, *quad));
            asked += 1;
        }
        super::preload::will_come(0);
        there + asked
    }

    /// Waits until most of what was asked for is made, so that its memory counts, and says whether enough RAM and commit are left. If physical RAM
    /// is short before the world is drawn and trimming is enabled, what the driver has of its own files in memory goes back first: it reads them
    /// whole, gigabytes, and looks into little of it. (Not on a thread of a frame's.)
    fn memory_for_more(&self) -> bool {
        use super::pipelines::ROOMY;
        use super::prepare::Headroom;
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let until = |waiting: u64| {
            let began = Instant::now();
            while self.pipelines.stats().waiting > waiting && began.elapsed() < Duration::from_secs(60) {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until(32);
        let free = Headroom::now();
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(now) = free
            && now.ram < ROOMY
            && !super::frames::world_drawn()
            && crate::system::trim::enabled()
            && last.is_none_or(|at| at.elapsed() > Duration::from_secs(20))
        {
            until(0);
            let mapped = crate::system::trim::the_drivers();
            *last = Some(Instant::now());
            let after = Headroom::now();
            tracing::info!(
                "PC renderer: {} MiB of memory ({} MiB commit) were free: the driver's files ({} MiB of them open) went back to Windows, now {} MiB ({} MiB commit) are",
                now.ram >> 20,
                now.commit >> 20,
                mapped >> 20,
                after.map_or(0, |h| h.ram) >> 20,
                after.map_or(0, |h| h.commit) >> 20,
            );
            return has_headroom(after);
        }
        has_headroom(free)
    }

    /// Whether the forms that fade are made ahead as well: not on a PC of the smallest kind, though more may stay there now ([`super::pipelines::roomier`]).
    fn fades_ahead(&self) -> bool {
        self.pipelines.most() > KEPT && !small_pc()
    }

    /// The engine has just created what no list knows ([`super::met`]): made now, not when a draw stands still for it.
    pub(crate) fn soon(&self, of: &Pipeline) {
        // (Not behind the thousands a start makes ahead: it is drawn with in the next frames, and takes up to half a second.)
        if self.fades_ahead() && may_fade(of) {
            drop(self.pipelines.prepare_next(of, true));
        }
        drop(self.pipelines.prepare_next(of, false));
        let named = [("compute", of.compute), ("mesh", of.mesh), ("vertex", of.vertex), ("pixel", of.pixel)];
        let named: Vec<_> = named.iter().filter_map(|(stage, hash)| hash.map(|h| format!("{stage} {h:016x}"))).collect();
        tracing::info!("PC renderer: a pipeline no list has is made as soon as it was created: {}", named.join(" with "));
    }

    /// Compiles those of `all` that are not kept on disk yet, on as many threads as there are, and returns when they are there: how many that were. The
    /// engine wants its compute programs one after the other while it enters the world, and stands still for each: with nothing prepared before play
    /// that took minutes, three seconds for each large one, on one thread.
    pub(crate) fn at_once(&self, all: &[Pipeline]) -> usize {
        let missing = |of: &&Pipeline| self.pipelines.missing(of, false).is_ok_and(|(m, _)| !matches!(m, Missing::Nothing | Missing::Never));
        let mut some: Vec<&Pipeline> = all.iter().filter(missing).collect();
        if some.is_empty() {
            return 0;
        }
        // (The largest first, or the last of them would keep everybody waiting for one thread.)
        some.sort_by_cached_key(|of| std::cmp::Reverse(self.pipelines.work(of)));
        self.pipelines.hurry(true);
        let made: Vec<_> = some.iter().map(|of| self.pipelines.prepare(of, false)).collect();
        made.iter().for_each(|m| _ = m.wait(Duration::from_secs(600)));
        self.pipelines.hurry(false);
        made.len()
    }

    /// Has the driver compile what is in this PC's own list ([`super::met`]) and not kept yet: some pipelines more after each run. How many that were.
    pub(crate) fn keep(&self, all: &[Pipeline]) -> usize {
        all.iter().filter(|of| self.pipelines.keep(of, false) == Ok(true)).count()
    }

    /// A turn of the pipelines is over ([`Pipelines::turn`]). Now and then it is written down what was drawn with lately.
    ///
    /// # Safety
    /// As there.
    pub(crate) unsafe fn turn(&self, through: &dyn Fn(Instant) -> bool) {
        // SAFETY: the caller's.
        let now = unsafe { self.pipelines.turn(through) };
        if now.is_multiple_of(LATELY)
            && let Some(d) = &self.drawn
        {
            d.lately(&self.pipelines.wanted_since(now - LATELY));
        }
    }

    fn note(&self, of: &Pipeline, quad: bool, words: &[u8]) {
        if let Some(d) = &self.drawn
            && d.note(of, quad, words)
            && !quad
            && super::frames::world_drawn()
            && let Some(news) = self.news.get()
        {
            let _ = news.send(of.clone());
        }
    }

    /// Has made what is likely now, whenever play draws with something nobody drew with before ([`super::kin`]). For a thread of its own; `kin` takes its
    /// time.
    pub(super) fn follow(&self, kin: impl FnOnce() -> super::kin::Listed) {
        let (tell, hears) = channel();
        let mut kin = kin();
        if self.news.set(tell).is_err() {
            return;
        }
        for of in hears {
            for likely in kin.met(&of) {
                if self.counts.guesses.load(Relaxed) < super::kin::MOST && self.guess(&likely) {
                    self.counts.guesses.fetch_add(1, Relaxed);
                }
            }
        }
    }

    /// Takes a pipeline from disk that is only likely to be drawn with. (Compiling one takes a hundred times as long: that waits until somebody draws with
    /// it.) Whether it did: not without memory to spare.
    fn guess(&self, of: &Pipeline) -> bool {
        let kept = has_headroom(super::prepare::Headroom::now()) && self.pipelines.missing(of, false).is_ok_and(|(m, _)| matches!(m, Missing::Nothing));
        if kept {
            drop(self.pipelines.prepare_next(of, false));
        }
        kept
    }

    /// What an API object of the engine's draws with. `None`: nobody knows it.
    pub(crate) fn of(&self, object: usize) -> Option<Arc<Program>> {
        self.described(object, (self.describe)(object)?)
    }

    fn described(&self, object: usize, words: Arc<[u8]>) -> Option<Arc<Program>> {
        let by_object = &self.by_object[object_set(object, self.by_object.len())].0;
        if let Some((w, p)) = by_object.read().unwrap_or_else(|e| e.into_inner()).get(&object)
            && Arc::ptr_eq(w, &words)
        {
            return p.clone();
        }
        let program = match created::pipeline(&words) {
            Ok(of) => {
                let whole = self.pipelines.get(&of, false);
                // What is drawn whole now fades sooner or later: its form for that is there by then, and nobody waits for it. (On a PC with memory enough:
                // there are two states of it then.)
                if self.fades_ahead() && may_fade(&of) {
                    let _ = self.pipelines.prepare(&of, true);
                }
                self.note(&of, false, &words);
                let (samples, sample_mask) = of.graphics.as_ref().map_or((1, 1), |g| (g.samples.Count.max(1), g.sample_mask));
                self.counts.objects.fetch_add(1, Relaxed);
                let light = light::part_of(&of);
                let bias = of.graphics.as_ref().and_then(list_bias::of);
                Some(Arc::new(Program { light, bias, role: super::recorder::estimate::role_of(&of), of, words: words.clone(), whole, quad: OnceLock::new(), hair: OnceLock::new(), no_depth: OnceLock::new(), samples, sample_mask }))
            }
            Err(why) => {
                self.counts.unknown.fetch_add(1, Relaxed);
                self.say(&format!("a pipeline's description: {why}"));
                None
            }
        };
        by_object.write().unwrap_or_else(|e| e.into_inner()).insert(object, (words, program.clone()));
        program
    }

    /// D3D12 requires UNKNOWN when no DSV is bound. With no depth/stencil storage
    /// the title's tests and writes are inactive. Keep the original PSO for draws
    /// that bind the view again, including the read-only case.
    pub(super) fn for_targets<'a>(&self, p: &'a Program, depth: bool) -> &'a Program {
        if depth || p.of.graphics.as_ref().is_none_or(|g| g.depth_format == DXGI_FORMAT_UNKNOWN) {
            return p;
        }
        p.no_depth.get_or_init(|| {
            let of = without_depth(&p.of).unwrap_or_else(|| p.of.clone());
            Box::new(Program {
                whole: self.pipelines.get(&of, false), of, words: p.words.clone(), quad: OnceLock::new(), hair: OnceLock::new(),
                no_depth: OnceLock::new(), samples: p.samples, sample_mask: p.sample_mask, light: p.light, bias: p.bias, role: p.role,
            })
        })
    }

    /// The first use on a list always goes through want(), including after eviction.
    /// A PSO already used by this very list is protected by the same lifetime as
    /// that first use. Recheck the published state once, without changing its age.
    pub(super) fn on_list<'a>(&self, p: &'a Program, quad: bool, previous: usize) -> Option<(&'a Arc<Made>, Option<usize>)> {
        use windows::core::Interface;
        if previous != 0 && !fine_candidate(&p.of, quad) && super::hooks::opt2()
            && let Some(made) = if quad { p.quad.get() } else { Some(&p.whole) }
            && Arc::as_ptr(made) as usize == previous
            && !light::left_out(p.light)
            && let Some(state) = made.state()
        {
            return Some((made, Some(state.as_raw() as usize)));
        }
        self.ready(p, quad).map(|made| (made, None))
    }

    /// The pipeline to draw with now. `None`: not yet, or never (counted), or the player wants none of it.
    pub(crate) fn ready<'a>(&self, p: &'a Program, quad: bool) -> Option<&'a Arc<Made>> {
        self.ready_at(p, quad, super::frames::now(), super::frames::world_drawn())
    }

    fn ready_at<'a>(&self, p: &'a Program, quad: bool, frame: u64, world_drawn: bool) -> Option<&'a Arc<Made>> {
        if light::left_out(p.light) {
            return None;
        }
        // Keep the stock pipeline ready for live upscaler changes, old packs, compilation or failure.
        if fine_candidate(&p.of, quad) && super::upscaler::who() == super::upscaler::Who::Dlss {
            let alternative = || Pipeline { form: super::pack::FINE_HAIR, ..p.of.clone() };
            if let Some(fine) = p.hair.get_or_init(|| {
                if !self.pipelines.has_hair_pair() {
                    tracing::warn!("Native: fine hair needs both matching programs. The usual hair is drawn; Prepare Shaders makes them");
                    return None;
                }
                Some(self.pipelines.get(&alternative(), false))
            }) {
                if self.pipelines.want(fine) { return Some(fine); }
                if fine.failed().is_none() { self.pipelines.request_again(fine, &alternative(), false); }
            }
        }
        let with_mask = || {
            self.note(&p.of, true, &p.words);
            self.pipelines.get(&p.of, true)
        };
        let made = if quad { p.quad.get_or_init(with_mask) } else { &p.whole };
        if self.pipelines.want(made) {
            return Some(made);
        }
        if let Some(why) = made.failed() {
            self.counts.without.fetch_add(1, Relaxed);
            self.say(why);
            return None;
        }
        // (It may only have been asked for ahead of its time, or its state went because nobody wanted it for long: now it is wanted.)
        self.pipelines.request_again(made, &p.of, quad);
        let in_world = should_budget_wait(made.is_compute(), world_drawn, self.wait_budget.limit().is_some());
        let budgeted = in_world && self.wait_budget.is_for(&p.of);
        let began = Instant::now();
        self.counts.standing.fetch_add(1, Relaxed);
        let there = if self.wait.is_zero() {
            false
        } else if budgeted {
            self.wait_budget.take(frame, |left| made.comes(left.min(self.wait))).unwrap_or(false)
        } else if self.wait_budget.keeps_once {
            made.comes_once(self.wait)
        } else {
            made.comes(self.wait)
        };
        self.counts.standing.fetch_sub(1, Relaxed);
        self.counts.waited_us.fetch_add(began.elapsed().as_micros() as u64, Relaxed);
        slow::spent(On::Programs, began.elapsed());
        if in_world && !budgeted {
            self.kept_waiting(p, frame, began.elapsed(), there);
        }
        if !there {
            if let Some(of) = made.stuck() {
                self.say(&format!("{of}: the driver has been compiling it for more than half a minute; what it draws is left out until it is there"));
            } else if let Some(why) = made.failed() {
                // (Whoever asks only once would else never hear why.)
                self.say(why);
            } else if budgeted {
                let n = self.counts.deferred.fetch_add(1, Relaxed);
                if n < 16 {
                    tracing::info!(
                        frame,
                        deferred = n + 1,
                        budget_ms = self.wait_budget.limit().map_or(0, |d| d.as_millis() as u64),
                        programs = %p.names(),
                        "PC renderer: deferred graphics draw while pipeline compiles on worker"
                    );
                }
            }
            self.counts.late.fetch_add(1, Relaxed);
        }
        there.then_some(made)
    }

    /// A draw that may be made only once waited for so long, which one that comes again would not have.
    #[cold]
    fn kept_waiting(&self, p: &Program, frame: u64, waited: Duration, there: bool) {
        if self.wait_budget.limit().is_none_or(|limit| waited <= limit) {
            return;
        }
        let n = self.counts.kept.fetch_add(1, Relaxed);
        if n < 16 {
            tracing::info!(
                frame,
                kept = n + 1,
                waited_ms = waited.as_millis() as u64,
                there,
                programs = %p.names(),
                "PC renderer: a draw that may be made only once waited for its pipeline"
            );
        }
        // (What it was to fill may stay empty until the game ends: whoever reads the log has to find it, however many waited before.)
        if !there && self.wait_budget.keeps_once && self.counts.lost.fetch_add(1, Relaxed) < 16 {
            tracing::warn!(
                frame,
                waited_ms = waited.as_millis() as u64,
                programs = %p.names(),
                "PC renderer: a draw that may be made only once is left out: its pipeline did not come"
            );
        }
    }

    fn say(&self, why: &str) {
        let mut f = self.failed.lock().unwrap_or_else(|e| e.into_inner());
        if f.len() < 40 && !f.iter().any(|w| w == why) {
            tracing::warn!(why, "PC renderer: a pipeline that will not draw");
            f.push(why.to_owned());
        }
    }

    pub(crate) fn waiting(&self) -> u64 {
        self.pipelines.stats().waiting
    }

    /// F9 subtracts those being made from the outstanding count to get the queue.
    pub(super) fn pipelines_are(&self) -> [u64; 3] {
        self.pipelines.stats().for_panel()
    }

    /// How draws wait, for the player ([`crate::panels::building`]).
    pub(super) fn waits(&self) -> crate::panels::building::Counts {
        let s = self.pipelines.stats();
        let [standing, waited] = [&self.counts.standing, &self.counts.waited_us].map(|n| n.load(Relaxed));
        crate::panels::building::Counts { standing, waited, compiled: s.made.saturating_sub(s.from_disk), loaded: s.from_disk }
    }

    /// Draws left out until their pipeline was there, and pipelines made.
    pub(super) fn late(&self) -> u64 {
        self.counts.late.load(Relaxed)
    }

    pub(super) fn made(&self) -> u64 {
        self.pipelines.stats().made
    }

    pub(crate) fn line(&self) -> String {
        let (c, s) = (&self.counts, self.pipelines.stats());
        let n = |v: &AtomicU64| v.load(Relaxed);
        format!(
            "pipelines: {} objects of the engine's ({} not understood), {} made in {:.0} ms of threads (longest {:.0} ms), {} of them from disk in {:.0} ms, {} gone again ({} \
             may stay), {} waiting, {} failed; \
             {} draws left out until theirs is there ({} deferred by wait budget), {} for good; waited {} ms; {} waited past the budget (may be drawn only once), {} of them in vain; {} guessed from what is beside them; {} root signatures; {}; {} drawn with so far, in all runs; {} begun ahead and then waited for; {}; {}",
            n(&c.objects),
            n(&c.unknown),
            s.made,
            s.milliseconds,
            s.longest_milliseconds,
            s.from_disk,
            s.from_disk_milliseconds,
            s.gone,
            self.pipelines.most(),
            s.waiting,
            s.failed,
            n(&c.late),
            n(&c.deferred),
            n(&c.without),
            n(&c.waited_us) / 1000,
            n(&c.kept),
            n(&c.lost),
            n(&c.guesses),
            s.signatures,
            self.pipelines.kept(),
            self.drawn.as_ref().map_or(0, Drawn::len),
            s.raised,
            self.pipelines.shortage(),
            super::meshtrim::line(),
        )
    }
}

/// Minimum free Windows commit required alongside [`super::pipelines::ROOMY`] RAM before preloading more pipelines.
const ROOMY_COMMIT: u64 = 4 << 30;

/// Keep the usual quarter for new draws and speculative requests. If sharing makes
/// the complete local draw history fit, let it finish, still subject to headroom.
fn preload_room(most: usize, there: usize, descriptions: usize, states: usize) -> usize {
    if there == 0 && states < descriptions && states <= most {
        return states;
    }
    (most - most.div_ceil(4)).saturating_sub(there)
}

#[test]
fn only_a_complete_shared_draw_history_can_use_the_reserve() {
    assert_eq!(preload_room(4096, 0, 4550, 3808), 3808);
    assert_eq!(preload_room(4096, 3808, 300, 300), 0);
    assert_eq!(preload_room(4096, 0, 4550, 4550), 3072);
    assert_eq!(preload_room(4096, 0, 4550, 4097), 3072);
    assert_eq!(preload_room(4096, 0, 4550, 4096), 4096);
    assert_eq!(preload_room(4096, 30, 4550, 3808), 3042);
    assert_eq!(preload_room(0, 0, 1, 1), 0);
}

fn has_headroom(free: Option<super::prepare::Headroom>) -> bool {
    free.is_some_and(|f| f.ram >= super::pipelines::ROOMY && f.commit >= ROOMY_COMMIT)
}

#[test]
fn state_scan_counts_the_same_states_as_the_pipeline_cache() {
    use super::bindings::tests::{Data, VERTEX};
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_D32_FLOAT;

    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let Some(code) = compiled("vs_6_0", "float4 main() : SV_Position { return float4(0,0,0,1); }") else { return };
    let pack = pack("state-scan", &[(99, 1, 0, Data::of(VERTEX).written(), code)]);
    let pipelines = Pipelines::new(&gpu.device, Arc::new(pack), 0).unwrap();
    let before: Vec<_> = [0.5, 0.0, 0.25, 0.125].map(|clamp| {
        let mut g = created::plain();
        g.depth_format = DXGI_FORMAT_D32_FLOAT;
        g.rasterizer.DepthBiasClamp = clamp;
        (Pipeline { compute: None, mesh: None, vertex: Some(99), pixel: None, graphics: Some(g), form: 0 }, false)
    }).into();
    let states: std::collections::HashSet<_> = before.iter().map(|(p, q)| Arc::as_ptr(&pipelines.prepare(p, *q))).collect();
    let programs = Programs::new(pipelines, Box::new(|_| None), Duration::ZERO);
    let now = programs.ahead(&before, 0);
    assert_eq!(now, if state_scan() { states.len() } else { before.len() });
    eprintln!("{} descriptions, {} physical states, {now} charged", before.len(), states.len());
}

#[test]
fn more_pipelines_need_both_ram_and_commit_headroom() {
    use super::pipelines::ROOMY;
    use super::prepare::Headroom;
    assert!(!has_headroom(None));
    assert!(!has_headroom(Some(Headroom { ram: ROOMY - 1, commit: ROOMY_COMMIT })));
    assert!(!has_headroom(Some(Headroom { ram: ROOMY, commit: ROOMY_COMMIT - 1 })));
    assert!(has_headroom(Some(Headroom { ram: ROOMY, commit: ROOMY_COMMIT })));
}

#[test]
fn recorder_sets_preserve_the_shard_mapping_and_rollback() {
    let rc3 = Recent::new(true, false);
    let fast = Recent::new(true, true);
    assert_eq!(Recent::new(false, true).sets.len(), 1);
    assert_eq!(rc3.sets.len(), 8);
    assert_eq!(fast.sets.len(), 32);
    for i in 0..4096 {
        let address = i * 160usize;
        let shard = address.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (usize::BITS - SET_BITS);
        assert_eq!(object_set(address, 1), 0);
        assert_eq!(object_set(address, rc3.sets.len()), shard);
        assert_eq!(object_set(address, fast.sets.len()) >> 2, shard);
    }
    let expected = match (super::pipelines::cache_opt(), super::dlss_inputs::says("LARP_PC_PSO_FAST_OPT")) {
        (false, _) => 1,
        (true, false) => 8,
        (true, true) => 32,
    };
    assert_eq!(Recent::default().sets.len(), expected);
}

#[test]
fn recent_programs_promote_hits_and_revalidate_recycled_addresses() {
    use super::bindings::tests::{COMPUTE, Data};
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;

    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let Some(code) = compiled("cs_6_0", "[numthreads(1,1,1)] void main() {}") else { return };
    let pack = pack("recent-programs", &[(17, 3, 0, Data::of(COMPUTE).written(), code)]);
    let words = || -> Arc<[u8]> { [&[1, 5][..], &17u64.to_le_bytes(), &[1]].concat().into() };
    let descriptions = Arc::new(RwLock::new((0..9).map(|_| words()).collect::<Vec<_>>()));
    let source = descriptions.clone();
    let asked = Arc::new(AtomicU64::new(0));
    let asks = asked.clone();
    let programs = Programs::new(
        Pipelines::new(&gpu.device, Arc::new(pack), 1).unwrap(),
        Box::new(move |i| {
            asks.fetch_add(1, Relaxed);
            source.read().unwrap().get(i).cloned()
        }),
        Duration::from_secs(20),
    );
    let mut recent = Recent::new(false, true);
    let first = recent.get_at(&programs, 0, 5).unwrap().clone();
    for i in 1..8 {
        recent.get_at(&programs, i, 5).unwrap();
    }
    assert!(Arc::ptr_eq(&first, recent.get_at(&programs, 0, 5).unwrap()));
    recent.get_at(&programs, 8, 5).unwrap();
    assert_eq!(recent.sets[0].each_ref().map(|s| s.as_ref().unwrap().object), [8, 0, 7, 6, 5, 4, 3, 2]);
    // Nothing was freed: the nine were looked at once each, and a hit does not ask again.
    assert!(Arc::ptr_eq(&first, recent.get_at(&programs, 0, 5).unwrap()));
    assert_eq!(asked.load(Relaxed), 9);
    // Something else was freed: each is looked at once more, where it stands, and is the same.
    for _ in 0..3 {
        assert!(Arc::ptr_eq(&first, recent.get_at(&programs, 0, 6).unwrap()));
    }
    assert_eq!(asked.load(Relaxed), 10);
    // All nine fit across sets. Even after another object is freed, only
    // the first access to each address has to revalidate its description.
    let mut wide = Recent::new(true, false);
    for generation in [5, 6] {
        let before = asked.load(Relaxed);
        for _ in 0..3 {
            for i in 0..9 {
                wide.get_at(&programs, i, generation).unwrap();
            }
        }
        assert_eq!(asked.load(Relaxed) - before, 9);
    }
    // Recycle the most recent address, without an intervening lookup.
    descriptions.write().unwrap()[0] = words();
    let replaced = recent.get_at(&programs, 0, 7).unwrap().clone();
    assert!(!Arc::ptr_eq(&first, &replaced));
    assert!(Arc::ptr_eq(&replaced, wide.get_at(&programs, 0, 7).unwrap()));
    assert_eq!(recent.sets[0].each_ref().map(|s| s.as_ref().unwrap().object), [0, 8, 7, 6, 5, 4, 3, 2]);
    assert!(Arc::ptr_eq(&replaced, &programs.of(0).unwrap()), "as without the recent ones");
    // One that is gone, with nothing in its place, is not drawn with.
    descriptions.write().unwrap().truncate(8);
    assert!(recent.get_at(&programs, 8, 8).is_none());
    assert!(wide.get_at(&programs, 8, 8).is_none());
    // Freeing an object of the engine's is what has them looked at again.
    recent.get(&programs, 0).unwrap();
    let before = asked.load(Relaxed);
    objects::tests::free_one();
    recent.get(&programs, 0).unwrap();
    assert_eq!(asked.load(Relaxed), before + 1);
    let replaced = &replaced;
    let (made, checked) = programs.on_list(replaced, false, 0).unwrap();
    assert_eq!(checked, None);
    let (_, rechecked) = programs.on_list(replaced, false, Arc::as_ptr(made) as usize).unwrap();
    assert_eq!(rechecked.is_some(), super::hooks::opt2());

    // A long cycle used to miss every time. Each new generation must still
    // revalidate every address, even if nothing was evicted locally.
    let mut fast = Recent::new(true, true);
    descriptions.write().unwrap().resize_with(128, words);
    for generation in [10, 11] {
        let before = asked.load(Relaxed);
        for _ in 0..3 {
            for i in 0..128 {
                fast.get_at(&programs, i, generation).unwrap();
            }
        }
        assert_eq!(asked.load(Relaxed) - before, 128);
    }
    let old = fast.get_at(&programs, 127, 11).unwrap().clone();
    descriptions.write().unwrap()[127] = words();
    let new = fast.get_at(&programs, 127, 12).unwrap();
    assert!(!Arc::ptr_eq(&old, new));
    assert!(Arc::ptr_eq(new, &programs.of(127).unwrap()));
    descriptions.write().unwrap().pop();
    assert!(fast.get_at(&programs, 127, 13).is_none());
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Time the recorder's program switch, readiness check and state/signature
/// lookup. No compilation, command submission or thread creation in the timer.
#[test]
#[ignore = "eight-worker lookup microbenchmark, run with optimized tequila-pc and --nocapture"]
fn recording_lookup_benchmark() {
    use std::hint::black_box;
    use std::sync::Barrier;
    use super::bindings::tests::{COMPUTE, Data};
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;
    use windows::core::Interface;

    const THREADS: usize = 8;
    const LOOKUPS: usize = 200_000;
    const STRIDE: usize = 160;
    let gpu = super::testgpu::Gpu::get().expect("benchmark requires D3D12");
    let code = compiled("cs_6_0", "[numthreads(1,1,1)] void main() {}").expect("benchmark requires DXC");
    let shaders: Vec<_> = (1..=128u64).map(|id| (id, 3, 0, Data::of(COMPUTE).written(), code.clone())).collect();
    let pack = Arc::new(pack("program-lookup-bench", &shaders));
    let words: Vec<Arc<[u8]>> = shaders.iter().map(|(id, ..)| [&[1, 5][..], &id.to_le_bytes(), &[1]].concat().into()).collect();
    let caches = [false, true].map(|optimized| {
        let words = words.clone();
        let programs = Programs::with_cache(
            Pipelines::new(&gpu.device, pack.clone(), 1).unwrap(),
            Box::new(move |address| words.get(address / STRIDE - 1).cloned()),
            Duration::from_secs(20),
            optimized,
        );
        for i in 1..=shaders.len() {
            let program = programs.of(i * STRIDE).unwrap();
            assert_eq!(program.of.compute, Some(i as u64));
            programs.ready(&program, false).unwrap();
        }
        programs
    });

    let measure = |optimized: bool, fast: bool, objects: usize, churn: bool| {
        let start = Barrier::new(THREADS);
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..THREADS).map(|worker| {
                let (programs, start) = (&caches[usize::from(optimized)], &start);
                scope.spawn(move || {
                    let mut recent = Recent::new(optimized, fast);
                    let mut held = None;
                    let mut previous = 0;
                    let mut lookup = |i: usize| {
                        // Also exercise short runs of draws and unrelated object frees.
                        let index = if churn { i / 4 } else { i };
                        let object = black_box((1 + (worker + index) % objects) * STRIDE);
                        let hit = if churn {
                            recent.get_at(programs, object, (i / 256) as u64)
                        } else {
                            recent.get(programs, object)
                        }.unwrap();
                        // As in Recorder::program_of, hold a new Arc only on a switch.
                        if held.as_ref().is_none_or(|p| !Arc::ptr_eq(p, hit)) {
                            held = Some(hit.clone());
                        }
                        let (made, checked) = programs.on_list(held.as_ref().unwrap(), false, previous).unwrap();
                        previous = Arc::as_ptr(made) as usize;
                        let state = checked.unwrap_or_else(|| made.state().unwrap().as_raw() as usize);
                        black_box((state, made.signature.as_ref().unwrap().as_raw()));
                    };
                    let warmup = if churn { 4 * objects } else { objects };
                    (0..warmup).for_each(&mut lookup);
                    start.wait();
                    let began = Instant::now();
                    (0..LOOKUPS).for_each(lookup);
                    began.elapsed()
                })
            }).collect();
            workers.into_iter().map(|worker| worker.join().unwrap()).max().unwrap()
        })
    };
    for (objects, churn) in [(1, false), (8, false), (32, false), (64, false), (128, false), (128, true)] {
        let mut samples = [Vec::new(), Vec::new(), Vec::new()];
        for round in 0..7 {
            for offset in 0..3 {
                let mode = (round + offset) % 3;
                samples[mode].push(measure(mode != 0, mode == 2, objects, churn));
            }
        }
        let [single, rc3, fast] = samples.map(|mut times| {
            times.sort_unstable();
            times[times.len() / 2].as_secs_f64() * 1e9 / (THREADS * LOOKUPS) as f64
        });
        println!("{THREADS} workers, working set {objects}, churn={churn}: single {single:.2}, RC3 {rc3:.2}, fast {fast:.2} ns/lookup (aggregate), {:.2}x vs RC3", rc3 / fast);
    }
}

#[test]
fn pipeline_wait_budget_parses_defaults_zero_and_numbers() {
    let default = Some(Duration::from_millis(DEFAULT_PIPELINE_WAIT_MS));
    assert_eq!(pipeline_wait_budget_of(None), default);
    assert_eq!(pipeline_wait_budget_of(Some("")), default);
    assert_eq!(pipeline_wait_budget_of(Some("   ")), default);
    assert_eq!(pipeline_wait_budget_of(Some("invalid")), default);
    for off in ["0", " 0 ", "off", "OFF", "false", "no"] {
        assert_eq!(pipeline_wait_budget_of(Some(off)), None, "{off:?}");
    }
    assert_eq!(pipeline_wait_budget_of(Some("12")), Some(Duration::from_millis(12)));
    assert_eq!(pipeline_wait_budget_of(Some(" 4 ")), Some(Duration::from_millis(4)));
}

#[test]
fn should_budget_wait_protects_compute_and_pre_world_draws() {
    assert!(should_budget_wait(false, true, true));
    assert!(!should_budget_wait(true, true, true), "compute pipelines must never be deferred");
    assert!(!should_budget_wait(false, false, true), "pre-world startup draws must wait in full");
    assert!(!should_budget_wait(false, true, false), "LARP_PIPELINE_WAIT_MS=0 disables the budget");
}

#[test]
fn wait_budget_shares_per_frame_refunds_unused_and_resets_next_frame() {
    let budget = WaitBudget::new(Some(Duration::from_millis(20)));
    let mut seen = Vec::new();
    // Frame 0 (must not collide with initial sentinel u64::MAX).
    let first = budget.take(0, |left| {
        seen.push(left);
        "fast"
    });
    assert_eq!(first, Some("fast"));
    assert_eq!(seen[0], Duration::from_millis(20));
    // Fast return refunded nearly all budget, so the next wait in the same frame still runs.
    let second = budget.take(0, |left| {
        seen.push(left);
        std::thread::sleep(left);
        "spent"
    });
    assert_eq!(second, Some("spent"));
    assert!(seen[1] > Duration::from_millis(10));
    // Budget is now exhausted for frame 0: returns None immediately.
    assert_eq!(budget.take(0, |_| panic!("must not wait with exhausted budget")), None);
    // Next frame resets the budget cleanly.
    let next = budget.take(1, |left| left);
    assert_eq!(next, Some(Duration::from_millis(20)));
}

#[test]
fn ready_at_defers_in_world_graphics_when_budget_is_spent() {
    use super::bindings::tests::{Data, VERTEX};
    use super::no_drop_once::tests::{MATERIAL, words as described};
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;

    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let Some(code) = compiled("vs_6_0", "float4 main() : SV_Position { return float4(0,0,0,1); }") else { return };
    let pack = pack("wait-budget-defer", &[(99, 1, 0, Data::of(VERTEX).written(), code)]);
    // Zero worker threads: pipeline stays uncompiled until we finish it manually.
    let pipelines = Pipelines::new(&gpu.device, Arc::new(pack), 0).unwrap();
    let of = Pipeline { pixel: None, ..created::pipeline(&described([99, 0], MATERIAL, 20, true, true)).unwrap() };
    let words: Arc<[u8]> = vec![0u8; 4].into();
    let whole = pipelines.get(&of, false);
    assert_eq!(whole.failed(), None);
    let program = Program {
        of,
        words,
        whole: whole.clone(),
        quad: OnceLock::new(), hair: OnceLock::new(),
        no_depth: OnceLock::new(),
        samples: 1,
        sample_mask: 1,
        bias: None, light: 0,
        role: None,
    };
    let programs = Programs::new(pipelines, Box::new(|_| None), Duration::from_secs(10))
        .with_wait_budget(Some(Duration::from_millis(5)));
    let began = Instant::now();
    // In-world graphics draw defers cleanly after ~5 ms instead of blocking for 10 s.
    assert!(programs.ready_at(&program, false, 10, true).is_none());
    assert!(began.elapsed() < Duration::from_secs(2));
    // Same frame hits exhausted budget immediately (0 ms).
    let instant = Instant::now();
    assert!(programs.ready_at(&program, false, 10, true).is_none());
    assert!(instant.elapsed() < Duration::from_millis(50));
    assert_eq!(programs.counts.deferred.load(Relaxed), 2);
    assert_eq!(programs.counts.late.load(Relaxed), 2);
    // Still fails to compile/finish cleanly? Drop ensures no hang.
    let _ = whole;
}

/// A program with these targets and depth, and what draws with it while nobody makes its pipeline (`threads`: 0) or somebody does.
/// `keeps_once`: as by default, or with `LARP_PC_NO_DROP_ONCE=0`.
#[cfg(test)]
fn drawing(name: &str, threads: usize, keeps_once: bool, budget: Duration, wait: Duration) -> Option<(Programs, super::testgpu::Gpu)> {
    use super::bindings::tests::{Data, PIXEL, VERTEX};
    use super::no_drop_once::tests::{MATERIAL, words};
    use super::pack::tests::pack;
    use super::pipelines::tests::compiled;

    let gpu = super::testgpu::Gpu::get()?;
    let vertex = compiled("vs_6_0", "float4 main(uint i : SV_VertexID) : SV_Position { return float4(i, 0, 0, 1); }")?;
    let one = compiled("ps_6_0", "float4 main() : SV_Target0 { return 0.5; }")?;
    let six = compiled("ps_6_0", "void main(out float4 a : SV_Target0, out float4 b : SV_Target1, out float4 c : SV_Target2, out float4 d : SV_Target3, out float2 e : SV_Target4, out float4 f : SV_Target5) { a = b = c = d = f = 0.5; e = 0; }")?;
    let programs = [(1, 1, 0, Data::of(VERTEX).written(), vertex), (2, 2, 0, Data::of(PIXEL).written(), one), (3, 2, 0, Data::of(PIXEL).written(), six)];
    let pack = pack(name, &programs);
    // The engine's objects: 1 is a material of the scene, 2 the table its lights are read from.
    let objects: [Arc<[u8]>; 2] = [words([1, 3], MATERIAL, 20, true, true).into(), words([1, 2], &[10], 0, false, false).into()];
    let pipelines = Pipelines::new(&gpu.device, Arc::new(pack), threads).unwrap();
    let mut programs = Programs::new(pipelines, Box::new(move |i| objects.get(i.checked_sub(1)?).cloned()), wait).with_wait_budget(Some(budget));
    programs.wait_budget.keeps_once = keeps_once;
    Some((programs, gpu))
}

#[test]
fn a_draw_that_is_made_once_outwaits_the_budget_and_one_that_comes_again_does_not() {
    let ms = Duration::from_millis;
    // (Nobody makes either pipeline: that is a driver that takes longer than all there is to wait.)
    let Some((programs, _gpu)) = drawing("once-waits", 0, true, ms(5), ms(300)) else { return };
    let [material, table] = [1, 2].map(|i| programs.of(i).unwrap());
    let took = |p: &Program, frame, world| {
        let began = Instant::now();
        assert!(programs.ready_at(p, false, frame, world).is_none());
        began.elapsed()
    };
    assert!(took(&material, 10, true) < ms(250), "the frame's budget");
    assert_eq!([&programs.counts.deferred, &programs.counts.kept].map(|n| n.load(Relaxed)), [1, 0]);
    // The budget of this frame is spent already. The table waits all the same, for as long as before there was one.
    assert!(took(&table, 10, true) >= ms(300));
    assert_eq!([&programs.counts.deferred, &programs.counts.kept, &programs.counts.late].map(|n| n.load(Relaxed)), [1, 1, 2]);
    // Before the world is there everything waits, and that is no matter of the budget's.
    assert!(took(&material, 11, false) >= ms(300) && took(&table, 11, false) >= ms(300));
    assert_eq!([&programs.counts.deferred, &programs.counts.kept].map(|n| n.load(Relaxed)), [1, 1]);
    assert_eq!(programs.counts.lost.load(Relaxed), 1);
    assert!(programs.line().contains("1 waited past the budget (may be drawn only once), 1 of them in vain"), "{}", programs.line());
}

#[test]
fn a_draw_that_is_made_once_is_there_whatever_the_budget() {
    // The driver takes its time here, and the budget is gone at once: only what waits in full finds its pipeline at the first ask.
    let Some((programs, gpu)) = drawing("once-is-there", 1, true, Duration::from_nanos(1), Duration::from_secs(60)) else { return };
    let table = programs.of(2).unwrap();
    assert!(programs.ready_at(&table, false, 1, true).is_some(), "the only draw of the table: {}", programs.line());
    // The scene's comes with one of the next frames.
    let material = programs.of(1).unwrap();
    let began = Instant::now();
    let frames = (2..).take_while(|&frame| {
        std::thread::sleep(Duration::from_millis(1));
        programs.ready_at(&material, false, frame, true).is_none() && began.elapsed() < Duration::from_secs(60)
    });
    let left_out = frames.count() as u64;
    assert!(programs.ready_at(&material, false, u64::MAX - 1, true).is_some(), "{}", programs.line());
    assert_eq!([&programs.counts.deferred, &programs.counts.late, &programs.counts.without].map(|n| n.load(Relaxed)), [left_out, left_out, 0]);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// The tables, bakes and kept shadows the engine fills once: whatever is spent of the budget, none of them goes by it, and turned off all do.
#[test]
fn what_lights_are_read_from_never_goes_by_the_budget() {
    use super::no_drop_once::tests::{MATERIAL, words};
    type Pass = (&'static [u32], u32, bool, bool);
    let once: [Pass; 6] = [(&[10], 0, false, false), (&[26], 0, false, false), (&[34], 0, false, false), (&[35], 0, false, false), (&[], 55, true, true), (&[28, 28, 28], 0, false, false)];
    let of = |(targets, depth, tests, writes): Pass| created::pipeline(&words([1, 2], targets, depth, tests, writes)).unwrap();
    let budget = |keeps_once| WaitBudget { keeps_once, ..WaitBudget::new(Some(Duration::from_millis(5))) };
    for pass in once {
        assert!(!budget(true).is_for(&of(pass)), "{pass:?}");
        assert!(budget(false).is_for(&of(pass)), "{pass:?} with LARP_PC_NO_DROP_ONCE=0");
    }
    assert!(budget(true).is_for(&of((MATERIAL, 20, true, true))) && !budget(true).is_for(&Pipeline::compute(1, 0)));
}

#[test]
fn turned_off_the_budget_is_for_every_draw_in_the_world_again() {
    let ms = Duration::from_millis;
    let Some((programs, _gpu)) = drawing("once-off", 0, false, ms(5), Duration::from_secs(20)) else { return };
    let began = Instant::now();
    for object in [1, 2] {
        assert!(programs.ready_at(&programs.of(object).unwrap(), false, 10, true).is_none());
    }
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_eq!([&programs.counts.deferred, &programs.counts.late, &programs.counts.kept].map(|n| n.load(Relaxed)), [2, 2, 0]);
}

#[test]
fn without_a_budget_nothing_is_told_apart() {
    let budget = WaitBudget::new(None);
    assert!(!budget.keeps_once && budget.is_for(&Pipeline::compute(1, 0)));
    let default = WaitBudget::new(Some(Duration::from_millis(DEFAULT_PIPELINE_WAIT_MS)));
    assert_eq!(default.keeps_once, super::no_drop_once::on());
}
