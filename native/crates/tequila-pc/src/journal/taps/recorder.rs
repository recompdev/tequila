//! What the journal hears of the recorder's draws, dispatches and textures.
use super::*;
use crate::render::lives;
use tequila_journal::raw;

/// What a draw's targets are like, the same in every session.
fn shapes(bound: &[Bound]) -> String {
    let to: Vec<String> = bound.iter().map(|b| b.shape()).map(|(w, h, format, layout)| format!("{w}x{h}:f{format}:{layout:?}")).collect();
    if to.is_empty() { "nothing".into() } else { to.join(" ") }
}

/// Work of ours beside the engine's: `says` which it reads and writes, or it only reads them all.
#[inline]
pub(super) fn aside(textures: &[Arc<Tex>], says: Option<(&[Arc<Tex>], &[Arc<Tex>])>) {
    let (reads, writes) = says.unwrap_or((textures, &[]));
    lives::reads_and_writes(reads.iter().map(|t| t.id), writes.iter().map(|t| t.id));
}

/// The same in a list of its own.
#[inline]
pub(super) fn alone(reads: &[u32], writes: &[u32], list: u64) {
    lives::reads_and_writes(reads.iter().copied(), writes.iter().copied());
    lives::closes(list);
}

/// A barrier of the engine's.
#[inline]
pub(super) fn barrier(tex: &Tex, layouts: [u32; 2], sub: [u32; 6]) {
    if lives::watching() {
        lives::barrier(tex.id, layouts, Range::of_barrier(sub, tex) == Range::whole(tex));
    }
}

/// These are drawn into from here on.
#[inline]
pub(super) fn targets(bound: &[Bound]) {
    if lives::watching() {
        bound.iter().for_each(|b| lives::seen(b.tex.id, b.layout != layouts::Layout::DepthRead));
    }
}

/// Entries of the engine's ready tables that a program names. (A view made for this draw alone says itself whose it is.)
#[inline]
pub(super) fn named(views: &Views, run: u32, numbers: &[(u8, u32)], halves: &[(u8, u32)]) {
    if run != NONE && lives::watching() {
        let named = numbers.iter().chain(halves).map(|&(_, e)| e).filter(|e| run.checked_add(*e).is_some_and(|slot| slot < TITLE));
        named.for_each(|e| views.tells(views.of(run + e), false));
    }
}

/// Marks a dispatch by its program, which is the same in every session. (An address may be another pipeline's later.) `false`: the journal does not ask.
pub(super) fn marks_dispatch(clock: &clock::Clock, open: &mut Open, hash: Option<Option<u64>>, name: impl FnOnce() -> String) -> bool {
    let Some(hash) = hash.flatten().filter(|_| clock::tap::lasting()) else { return false };
    // (With the name the game has for it.)
    clock.mark(open, hash, || crate::journal::with_names(name(), [hash]));
    true
}

/// The entries of tables that a program takes: how, the table's slot, and which. As a frame's list names them (`write_down`).
fn entries(plan: &Plan) -> impl Iterator<Item = (u8, u8, u32)> {
    let of_stage = |s: &StagePlan| {
        let kinds = [(b't', &s.srvs), (b'u', &s.uavs)].into_iter();
        let runs = kinds.flat_map(|(l, runs)| runs.iter().flat_map(move |run| run.views.iter().map(move |(_, v)| (l, v.slot, v.entry))));
        let plain = s.cbvs.iter().map(|v| (b'b', v.slot, v.entry)).chain(s.raw_srvs.iter().map(|v| (b'r', v.slot, v.entry)));
        plain.chain(runs).collect::<Vec<_>>()
    };
    plan.stages.iter().flat_map(of_stage).chain(plan.slot_entries.iter().map(|&(slot, entry)| (b'n', slot, entry)))
}

impl Recorder {
    /// Marks a draw by what it draws into, which is the same in every session, and in a burst by its programs too. `false`: the journal does not ask.
    pub(super) fn marks_draw(&mut self) -> bool {
        if !clock::tap::lasting() {
            return false;
        }
        let (Some(clock), Some(open)) = (clock::running(), &mut self.open) else { return true };
        let (bound, program) = (&self.bound, &self.program);
        let mut kind = DefaultHasher::new();
        bound.iter().for_each(|b| b.shape().hash(&mut kind));
        let kind = kind.finish() | 1 << 63;
        let name = || format!("draws to {}", shapes(bound));
        if let Some((_, program)) = program.as_ref().filter(|_| crate::journal::bursts()) {
            let [_, vertex, pixel] = program.hashes();
            let own = [program.mesh(), vertex, pixel];
            let mut fine = DefaultHasher::new();
            (kind, own).hash(&mut fine);
            let said = || format!("draws {} to {}", crate::journal::with_names(program.names(), own.into_iter().flatten()), shapes(bound));
            clock.mark_fine(open, kind, name, fine.finish() | 1 << 63, said);
        } else {
            clock.mark(open, kind, name);
        }
        true
    }

    /// A draw or a dispatch comes next: in the lab the card is to be through with all before it.
    #[inline]
    pub(super) fn gives(&self) {
        if crate::journal::lab()
            && let Some(open) = &self.open
        {
            crate::journal::lab_before(&open.list);
        }
    }

    /// A draw is recorded.
    ///
    /// # Safety
    /// As [`Self::says`], on the thread that has the context.
    #[inline]
    pub(super) unsafe fn given_draw(&mut self, work: &Work, made: &Made) {
        if lives::of_bytes() {
            // SAFETY: the caller's.
            unsafe { self.hears(Pipe::Graphics, made) };
        }
        if crate::journal::bursts() || crate::journal::keeps() || crate::journal::lab() {
            let (work, count, instances) = match *work {
                Work::Vertices { count, instances, .. } => (0, Some(count.into()), Some(instances)),
                Work::Indices { count, instances, .. } => (1, Some(count.into()), Some(instances)),
                Work::Groups { count } => (2, Some(count.into()), None),
                Work::Indirect { kind, .. } => (match kind { 0 => 3, 1 => 4, _ => 5 }, None, None),
            };
            // SAFETY: the caller's.
            unsafe { self.given(Pipe::Graphics, made, work, count, instances) };
        }
    }

    /// A dispatch is.
    ///
    /// # Safety
    /// As [`Self::given_draw`].
    #[inline]
    pub(super) unsafe fn given_dispatch(&mut self, pipe: Pipe, made: &Made, groups: &[u32], indirect: bool) {
        if crate::journal::bursts() || crate::journal::keeps() || crate::journal::lab() {
            // SAFETY: the caller's.
            unsafe { self.given(pipe, made, 6, (!indirect).then(|| groups.iter().map(|&n| u64::from(n)).product()), None) };
        }
    }

    /// The bytes that a draw or a dispatch is given in a way that says nothing by itself: through views the engine keeps, as constants or plain bytes in any
    /// table, and by an entry's number in a table made for this work alone. ([`named`] has those of the ready tables, and a view made for the work says itself
    /// what it shows.) Until 31 Dec 2026 nobody heard these: buffers in use counted as unused.
    ///
    /// # Safety
    /// As [`Self::says`].
    #[cold]
    unsafe fn hears(&mut self, pipe: Pipe, made: &Made) {
        // SAFETY: the caller's.
        let Some(roots) = (unsafe { pipe.roots(self.ctx) }) else { return };
        let (n, r) = (usize::from(pipe != Pipe::Graphics), self.shared());
        for (letter, slot, entry) in entries(&made.plan).filter(|e| matches!(e.0, b'b' | b'r' | b'n')) {
            let Some(i) = roots.table_at(slot) else { continue };
            let record = self.slot_record(n, i, entry);
            let Some(place) = self.persistent(record) else { continue };
            if letter == b'n' && self.tables[n][i].run != NONE {
                continue;
            }
            // SAFETY: a record the engine keeps.
            match unsafe { r.views.own_bytes_shown(record) } {
                Some((at, len)) => lives::bytes(if letter == b'b' { lives::For::Constants } else { lives::For::Reads }, at, len, false),
                None if letter == b'n' => r.views.tells(r.views.of(place), false),
                None => {}
            }
        }
    }

    /// All that a draw or a dispatch has bound, as `raw::Bound` has it.
    ///
    /// # Safety
    /// As [`Self::says`].
    #[cold]
    unsafe fn all_bound(&mut self, draw: u32, pipe: Pipe, made: &Made, to: &mut Vec<raw::Bound>) {
        // SAFETY: the caller's, all the way down.
        unsafe {
            let Some(roots) = pipe.roots(self.ctx) else { return };
            let (n, r) = (usize::from(pipe != Pipe::Graphics), self.shared());
            for (letter, slot, entry) in entries(&made.plan) {
                let Some(i) = roots.table_at(slot) else { continue };
                let record = self.slot_record(n, i, entry);
                let in_table = || self.tables[n][i].cells.get(entry as usize).map_or(NONE, |c| c.slot);
                let shown = if record == 0 { NONE } else { self.persistent(record).map_or_else(in_table, |place| r.views.of(place)) };
                let texture = if shown == NONE { 0 } else { r.views.texture_in(shown) };
                let (what, at, len) = if record == 0 {
                    (raw::NOTHING, 0, 0)
                } else if texture != 0 {
                    (raw::TARGET, texture.into(), 0)
                } else if let Some((at, len)) = r.views.own_bytes_shown(record) {
                    (raw::BYTES, at, len)
                } else {
                    let object = match r.views.read(record) {
                        Some(Says::Shader { resource, .. } | Says::Unordered { resource, .. }) => resource.object as u64,
                        _ => 0,
                    };
                    (raw::TEXTURE, object, 0)
                };
                to.push(raw::Bound { draw, letter, slot, entry, what, at, len });
            }
            let (_, _, shader, unordered) = pipe.values();
            for stage in &made.plan.stages {
                for (letter, all, (first, count), values) in [(b'T', &stage.root_srvs, roots.shader, shader), (b'U', &stage.root_uavs, roots.unordered, unordered)] {
                    for v in all {
                        let i = v.slot.wrapping_sub(first);
                        let at = if i < count { r.space.title_address(ctx!(self, values + 8 * usize::from(i))) } else { 0 };
                        to.push(raw::Bound { draw, letter, slot: v.slot, entry: 0, what: if at == 0 { raw::NOTHING } else { raw::BYTES }, at, len: 0 });
                    }
                }
                for s in &stage.structures {
                    let at = roots.table_at(s.slot).and_then(|i| self.structure_named(n, i, s.entry)).unwrap_or(0);
                    to.push(raw::Bound { draw, letter: b'S', slot: s.slot, entry: s.entry, what: if at == 0 { raw::NOTHING } else { raw::BYTES }, at, len: 0 });
                }
            }
        }
    }

    /// A dispatch has what it is given.
    ///
    /// # Safety
    /// As [`Self::says`], on the thread that has the context.
    #[inline]
    pub(super) unsafe fn dispatched(&mut self, pipe: Pipe, made: &Made, hash: Option<u64>, groups: u32, indirect: Option<u64>) {
        if lives::of_bytes() {
            // SAFETY: the caller's.
            unsafe { self.hears(pipe, made) };
            lives::dispatched(hash.unwrap_or(0));
        }
        // SAFETY: the caller's.
        unsafe { crate::journal::dispatched(self, pipe, hash, groups, indirect) };
    }

    /// Writes a draw or a dispatch down for the journal: which of its kinds of work, how many of what, and in how many instances.
    ///
    /// # Safety
    /// As [`Self::given_draw`].
    unsafe fn given(&mut self, pipe: Pipe, made: &Made, work: u64, count: Option<u64>, instances: Option<u32>) {
        let (Some(open), Some((_, program))) = (&self.open, &self.program) else { return };
        let [compute, vertex, pixel] = program.hashes();
        let programs = [compute, program.mesh(), vertex, pixel];
        let given = crate::journal::Given { list: open.number, work, count, instances: instances.map(u64::from), programs };
        let forms = || program.forms(&self.r.programs);
        let into = || {
            compute.is_none().then(|| {
                let mut key = DefaultHasher::new();
                self.bound.iter().for_each(|b| b.shape().hash(&mut key));
                (key.finish(), || shapes(&self.bound))
            })
        };
        if crate::journal::lab() {
            crate::journal::lab_after(&open.list, &given, forms, into());
        } else if crate::journal::bursts() {
            let draw = crate::journal::given_to_card(&given, forms, into());
            // SAFETY: the caller's.
            crate::journal::had_bound(|to| unsafe { self.all_bound(draw, pipe, made, to) });
        } else {
            let mut mix = crate::journal::Mix::default();
            programs.hash(&mut mix);
            if compute.is_none() {
                self.bound.iter().for_each(|b| b.shape().hash(&mut mix));
            }
            crate::journal::kept(&given, mix.finish(), forms, || into().map(|(key, name)| (key, name())));
        }
    }

    /// The same for a place in the heap of all views, as programs name one.
    ///
    /// # Safety
    /// As [`Self::says`], and the engine has a view there.
    pub(crate) unsafe fn view_bytes(&self, place: u32) -> Option<(u64, u64)> {
        // SAFETY: the caller's.
        (place < TITLE).then(|| unsafe { self.r.views.own_bytes_shown(self.first_view() + 32 * u64::from(place)) }).flatten()
    }

    /// See [`Space::read_own`](super::space::Space::read_own).
    ///
    /// # Safety
    /// See there.
    pub(crate) unsafe fn read_own(&self, address: u64, to: *mut u8, len: u64) -> bool {
        // SAFETY: the caller's.
        unsafe { self.r.space.read_own(address, to, len) }
    }
}
