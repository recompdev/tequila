//! The recorder's part of [`super::super::vipt`]: which of the engine's dispatches ours stand before or behind.
//!
//! Before one of them ours take over what the engine gave it: where the frame's materials and structures are, its lamps, sun and sky, what the
//! picture shows. The final gather of its light probes is where a frame's paths are made. Behind the passes that hand light on to the final shading
//! ours is put where that reads it. Until ours is there the engine's own stays: nothing is taken away that is not replaced in the same frame.
use super::super::vipt::{
    ClearedProbes, ClearedTiles, Tracer, HERE, Recording, Scenes,
    tracer::{self, Steps, root},
    places::hash,
    settings,
};
use super::*;
use crate::render::plan::TableView;
use std::sync::LazyLock;

/// What was done in the part of the engine's list that is recorded now ([`Recorder::segment`]). (Lists are recorded side by side, also those of two
/// frames: no count of frames says this.)
#[derive(Default)]
pub(super) struct Segment {
    /// The paths of this frame. The engine's gather is two dispatches, one for each kind of tiles, in either order.
    gathered: bool,
    /// Whether `vipt_paths` succeeded in this segment (gating vanilla `GATHER_A`/`GATHER_B` pruning).
    gather_ok: bool,
    /// Whether `vipt_panes(false)` succeeded before `PANES`/`PANES_RAW` in this segment.
    glass_ok: bool,
    /// Whether `sunRecords` captured material slots before `SUN_RECORDS` in this segment.
    sun_records_ok: bool,
    /// The lamps, the sun and the sky.
    lights: bool,
    /// What the engine's passes for the sun's shade read.
    sun: bool,
    /// Only the next dispatch in this segment may use this proof.
    pub(super) cleared: Option<Cleared>,
}

pub(super) enum Cleared {
    Tiles(ClearedTiles),
    Probes(ClearedProbes),
}

// Only native overrides with an unconditional exit on negative probe depth before any UAV write.
// (SRV raw shift index, number of records read by this dispatch.)
fn probe_reads(program: u64, groups: u32) -> Option<(u8, u32)> {
    match hash::OF_PROBES.iter().position(|&h| h == program)? {
        1 => Some((13, groups.div_ceil(4))), // cb6a: four groups per probe
        5 => Some((14, groups)),             // 6bb4: one group per probe
        6 => Some((15, groups)),             // 8cb2: one group per probe (exits on depth < 0 before any UAV write)
        8 => Some((15, groups.checked_mul(2)?)), // 17e7: two probes per group
        _ => None,
    }
}

/// What follows the programs of [`Recorder::vipt_beside`].
#[derive(Clone, Copy, PartialEq)]
enum Then {
    /// The engine's own work: it sees what they wrote.
    Theirs,
    /// Our own programs at once ([`Recorder::vipt_ours`]), which begin by waiting for all there is.
    Ours,
}

/// A kind of program, for the times of passes.
fn kind(name: &str) -> u64 {
    // (FNV-1a. The lowest numbers are those of the engine's own passes.)
    let sum = name.bytes().fold(0xcbf2_9ce4_8422_2325u64, |sum, b| (sum ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3));
    sum | 1 << 63
}

/// The programs of the pixels of lamps that are drawn as bodies: points, spots, capsules, plates, by the numbers lamps of ours have. With each: where
/// the number of its first lamp is, its list, and the pictures it throws (at which place of the table of ours, which entry, which shape).
const LAMPS: [(u64, u32, u32, (u32, u32, u8)); 4] = [
    (0x55e5_2a40_b5d7_9b20, 7, 3, (20, 5, 9)),
    (0xc94c_4c7b_5775_cc2b, 11, 1, (20, 6, 7)),
    (0xa885_ba5d_98ce_46bf, 9, 4, (20, 5, 9)),
    (0x1407_289e_381d_f336, 10, 0, (19, 6, 7)),
];

/// What is bound for each of [`LAMPS`]. They are made once: what a recorder keeps of a run it keeps by its address, so one that is made for a draw and
/// gone behind it would be taken for the next one at that place, which may be of another kind of lamps.
static LAMP_RUNS: LazyLock<[Run; 4]> = LazyLock::new(|| std::array::from_fn(lamp_run));

fn lamp_run(kind_of: usize) -> Run {
    const TABLE: u32 = 22;
    let view = |at, slot, entry, shape| (at, TableView { shift_index: if shape == 11 { at as u8 } else { 0xff }, slot, entry, shape });
    let (_, _, lamps, (at, entry, shape)) = LAMPS[kind_of];
    let hues = if kind_of == 3 { 14 } else { 15 };
    let mut views = vec![view(0, 1, lamps, 11), view(1, 0, 25, 11), view(8, 0, 85, 2), view(hues, 0, 138, 2), view(at, 1, entry, shape)];
    views.sort_by_key(|v| v.0);
    Run::new(0, TABLE, views)
}

impl Recorder {
    // Read the actual b129 binding used by noProbes. A copy, a missing
    // view or a grid larger than the dispatch has no CPU-side proof.
    unsafe fn marked_probes(&mut self, pipe: Pipe, tracer: &Tracer, frame: u64) -> Option<Cleared> {
        let plan = tracer.beside(hash::PROBES)?.plan;
        let cb = plan.stages.first()?.cbvs.iter().find(|v| (v.slot, v.entry) == (1, 8))?;
        let va = *self.sets[1].values.get(cb.param as usize)?;
        if self.sets[1].bound_mask & (1 << cb.param) == 0 || va == 0 || va == self.r.nothing.va {
            return None;
        }
        let mut grid = [0u32; 2];
        // SAFETY: current title bindings, as in resolve_height. Space checks the mapped range.
        unsafe {
            let (at, size) = Views::constants_at(self.record_at(pipe, 1, 8)?)?;
            let space = &self.r.space;
            let at = space.title_address(at);
            if size < 72 || at == 0 || va != space.va(at) || !space.read(at.checked_add(64)?, grid.as_mut_ptr().cast(), 8) {
                return None;
            }
            let [w, h] = grid;
            let (base, bytes) = self.bytes_at(pipe, 1, 5)?;
            if base == 0 || !(1..=512).contains(&w) || !(1..=256).contains(&h) || u64::from(w * h) * 12 > bytes {
                return None;
            }
            // noProbes marks every 12-byte probe record in the UAV up to the [64,32,1] dispatch (512x256).
            let count = (bytes / 12).min(512 * 256) as u32;
            Some(Cleared::Probes(ClearedProbes { frame, base, count }))
        }
    }

    /// Called after handle capture. Nothing here authorizes dropping history,
    /// refracted water, or fallback lamps on the basis of a shader hash alone.
    pub(super) unsafe fn vipt_skip(&mut self, pipe: Pipe, made: &Made, cleared: Option<&Cleared>, groups: [u32; 3], indirect: Option<u64>) -> Option<usize> {
        let program = self.hashes()[0]?;
        let mirror = hash::MIRROR_TRACES.contains(&program);
        let seen_n = if mirror { HERE.counts.mirror_seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1 } else { 0 };
        let frames = self.r.space.frames();
        if !vipt::pruning() || !HERE.replaces_light(frames) || prove::on() { return None; }
        // Native PT full-pipeline pruning (after `vipt_before` has captured/traced VIPT replacements):
        // - `GATHER_A`/`GATHER_B`: vanilla ScreenProbes FinalGather replaced by VIPT `paths` + `CUT_LIGHT` in `putLight`.
        // - `WATER_RAYS`: vanilla water raytrace replaced by VIPT `panes(true)` + `waterPut`/`waterPutRaw`.
        // - Both glass resolves map their float/packed pair to glassPut's u0/u1.
        // - Keep GLEAM_FILTER: putGleam does not produce tileCount, nextTiles or outMeta (u0..u2).
        // - MOTION's u0..u3 have no verified replacement. Experimental opt-in only.
        // - `SUN_RECORDS`: vanilla distant RT sun trace (after `sunRecords` captured material slots).
        match program {
            hash::GATHER_A | hash::GATHER_B if settings::prune_gather() && !(self.vipt.gathered && !self.vipt.gather_ok) => return Some(1),
            _ if hash::WATER_RAYS.contains(&program) && settings::prune_water() && HERE.has_water(frames) => return Some(2),
            hash::PANES | hash::PANES_RAW if settings::prune_glass() && self.vipt.glass_ok => return Some(3),
            hash::GLEAM_BLUR if settings::prune_gleam() => return Some(0),
            hash::GLEAM_RAW if settings::prune_gleam() && settings::prune_raw_gleam() => return Some(0),
            hash::MOTION if settings::prune_motion() => return Some(1),
            hash::SUN_RECORDS if settings::prune_sun_distant() && self.vipt.sun_records_ok => return Some(4),
            _ => {}
        }
        if let Some(at) = indirect {
            let addr = self.r.space.title_address(at);
            let local_tiles = match cleared { Some(Cleared::Tiles(t)) => Some(*t), _ => None };
            let tiles = local_tiles.or_else(|| HERE.tiles_for(frames));
            if let Some(tiles) = tiles && tiles.skip(Some(program), addr, frames) {
                return Some(0);
            }
            if mirror && seen_n <= 3 {
                tracing::info!("VIPT prune diag mirror#{seen_n}: frame={frames} addr={addr:#x} tiles={:?}", tiles.map(|t| (t.frame, t.views)));
            }
            if probe_reads(program, 1).is_some() {
                static INDIRECT_PROBE_DIAG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if INDIRECT_PROBE_DIAG.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
                    tracing::info!("VIPT prune diag probe_indirect: hash={program:016x} frame={frames} addr={addr:#x}");
                }
            }
            return None;
        }
        // Empty direct dispatches still pass through the engine's state and capture hooks.
        if groups.contains(&0) {
            return match program {
                _ if mirror => Some(0),
                _ if hash::WATER_RAYS.contains(&program) && HERE.has_water(frames) => Some(2),
                hash::PANES | hash::PANES_RAW => Some(3),
                hash::LAMP_SHADOWS if settings::prune_lamps() => Some(4),
                _ => None,
            };
        }
        let (shift, needed) = probe_reads(program, groups[0])?;
        static PROBE_DIAG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let local_probes = match cleared { Some(Cleared::Probes(p)) => Some(*p), _ => None };
        let probes = local_probes.or_else(|| HERE.probes_for(frames));
        let Some(probes) = probes else {
            if PROBE_DIAG.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
                tracing::info!("VIPT prune diag probe: hash={program:016x} frame={frames} groups={groups:?} reason=no_marked_probes");
            }
            return None;
        };
        let usual = self.program.as_ref().is_some_and(|p| p.1.is_usual(made));
        if probes.frame != frames || needed > probes.count || groups[1..] != [1, 1] || !settings::prune_probes()
            || self.first_group != 0 || self.first_word.is_some() || !usual
        {
            if PROBE_DIAG.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
                tracing::info!(
                    "VIPT prune diag probe: hash={program:016x} frame={frames} probes_frame={} groups={groups:?} needed={needed}/{} usual={usual} first_group={} first_word={}",
                    probes.frame, probes.count, self.first_group, self.first_word.is_some()
                );
            }
            return None;
        }
        let [stage] = &made.plan.stages[..] else { return None };
        let mut views = stage.srvs.iter().flat_map(|run| &run.views).map(|(_, v)| v).filter(|v| v.shape == 11 && v.shift_index == shift);
        let Some(view) = views.next() else {
            if PROBE_DIAG.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
                let shifts: Vec<u8> = stage.srvs.iter().flat_map(|run| &run.views).filter(|(_, v)| v.shape == 11).map(|(_, v)| v.shift_index).collect();
                tracing::info!("VIPT prune diag probe: hash={program:016x} shift={shift} missing in srvs={shifts:?}");
            }
            return None;
        };
        if views.next().is_some() { return None; }
        // vipt_before does not bind unknown programs. Refresh the consumer's
        // table before comparing it, otherwise the producer's cells may remain.
        // SAFETY: current compute context, same as vipt_before.
        let (at, bytes) = unsafe {
            let roots = pipe.roots(self.ctx)?;
            let table = roots.table_at(view.slot)?;
            self.table(pipe, 1, table, &roots);
            self.bytes_at(pipe, view.slot, view.entry)?
        };
        let ok = at == probes.base && bytes >= u64::from(needed) * 12;
        if !ok && PROBE_DIAG.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 3 {
            tracing::info!("VIPT prune diag probe: hash={program:016x} addr={at:#x}!=base={:#x} bytes={bytes} needed_bytes={}", probes.base, u64::from(needed) * 12);
        }
        ok.then_some(1)
    }

    /// Keep independent work ahead of the first path dependency on this list.
    /// Safety: same open context as vipt_before and vipt_behind.
    unsafe fn vipt_needs_paths(&mut self) -> bool {
        if self.worked
            && self.open.as_ref().is_some_and(|o| !o.reads_vipt_paths)
            && settings::async_queue()
            && self.shared().lists.beside()
            && !listing::on()
        {
            self.split();
            // SAFETY: continue the same engine segment after the split.
            if !unsafe { self.begin() } {
                return false;
            }
        }
        let Some(open) = &mut self.open else { return false };
        open.reads_vipt_paths = true;
        true
    }

    /// Before a dispatch of the engine's whose pipeline is known. (Only asked where the light can be ours: [`vipt::open`].)
    ///
    /// # Safety
    /// As [`Self::dispatch`], with a list open and the engine's barriers told.
    pub(super) unsafe fn vipt_before(&mut self, pipe: Pipe) -> Option<Recording<'static>> {
        let program = self.hashes()[0]?;
        if !vipt::knows(program) {
            return None;
        }
        let tracer = HERE.tracer()?;
        let frames = self.shared().space.frames();
        const ONCE: [u32; 3] = [1, 1, 1];
        // SAFETY: the caller's, all the way down.
        unsafe {
            // The put passes are independent, but Steps::panes rebuilds OFF_READY
            // and OFF_GRID, and glassInputs writes depth read by bulb(). If these
            // precede gather there is no current paths signal to wait for.
            // Lamp and sun inputs also write the world buffer used by paths.
            if (matches!(program, hash::PANES | hash::PANES_RAW | hash::LIGHTS | hash::SUN_FIRST) || hash::WATER_RAYS.contains(&program))
                && HERE.runs(frames)
                && !self.vipt_needs_paths()
            {
                return None;
            }
            // (What is bound for this dispatch, not for the one before: [`Self::says`] looks in what was brought up to date last.)
            let roots = pipe.roots(self.ctx)?;
            for i in 0..4 {
                self.table(pipe, 1, i, &roots);
            }
            match program {
                hash::PROBE_TRACE => {
                    // (Its first two structures are of what is near: what stands still, and what moves, grows or was put there.)
                    let at = roots.table_at(1);
                    let mut near = |entry| at.and_then(|i| self.structure_named(1, i, entry));
                    let near = [near(1), near(3)];
                    HERE.scenes_said(frames, near.map(|at| at.unwrap_or(0)));
                    self.vipt_beside(&tracer, pipe, program, &[("records", ONCE)], Then::Theirs);
                    // noProbes marks sky, not a zero dispatch count. Keep the chain's
                    // clears, counters and history even when its rays are culled.
                    None
                }
                hash::LIGHTS => {
                    if !std::mem::replace(&mut self.vipt.lights, true) {
                        let jobs = [("lampsBegin", ONCE), ("lampsMask", [64, 1, 1]), ("lampsCopy", [4, 1, 1]), ("sky", [4, 4, 1]), ("clouds", [32, 32, 1]), ("skyFine", [32, 32, 1])];
                        self.vipt_beside(&tracer, pipe, program, &jobs, Then::Theirs);
                    }
                    None
                }
                // (These each time: the tables may move from one to the next.)
                hash::SUN_RECORDS | hash::MATERIALS | hash::SERIES | hash::LAMP_SHADOWS => {
                    let name = match program {
                        hash::SUN_RECORDS => "sunRecords",
                        hash::MATERIALS => "materials",
                        hash::SERIES => "series",
                        _ => "nightInputs",
                    };
                    let ok = self.vipt_beside(&tracer, pipe, program, &[(name, ONCE)], Then::Theirs);
                    if program == hash::SUN_RECORDS {
                        self.vipt.sun_records_ok = ok;
                    }
                    None
                }
                hash::SUN_FIRST => {
                    self.vipt.sun = HERE.runs(frames) && self.vipt_beside(&tracer, pipe, program, &[("sunInputs", ONCE)], Then::Theirs);
                    None
                }
                hash::GATHER_A | hash::GATHER_B => {
                    if !std::mem::replace(&mut self.vipt.gathered, true) {
                        let made = self.vipt_paths(&tracer, pipe, program, frames);
                        self.vipt.gather_ok = made.is_ok();
                        HERE.gathered(frames, made);
                    }
                    None
                }
                hash::PANES | hash::PANES_RAW if HERE.runs(frames) => {
                    let [x, y] = HERE.groups(tracer.level);
                    let made = self.vipt_beside(&tracer, pipe, program, &[("glassInputs", [x, y, 1])], Then::Ours) && self.vipt_panes(&tracer, false, [x, y], frames);
                    self.vipt.glass_ok = made;
                    made.then_some(tracer)
                }
                hash::PANES | hash::PANES_RAW => {
                    self.vipt.glass_ok = false;
                    None
                }
                // (All there is to know of water is bound here, and only here: its last pass comes in two forms, one of which knows no depth.)
                _ if hash::WATER_RAYS.contains(&program) => {
                    if HERE.runs(frames) {
                        let [x, y] = HERE.groups(tracer.level);
                        if self.vipt_beside(&tracer, pipe, program, &[("waterBegin", ONCE), ("waterInputs", [x, y, 1])], Then::Ours) && self.vipt_panes(&tracer, true, [x, y], frames) {
                            HERE.water_made(frames);
                        }
                    }
                    None
                }
                hash::WATERS | hash::WATERS_RAW if !HERE.has_water(frames) => None,
                _ => Some(tracer),
            }
        }
    }

    /// Whether the last dispatch made the engine's mirrors, and ours go over them: nothing of what Ray Reconstruction needs of its own is done to those.
    pub(super) fn vipt_mirrors(&self) -> bool {
        self.hashes()[0] == Some(hash::GLEAM_RAW) && HERE.replaces_light(self.shared().space.frames())
    }

    /// Behind that dispatch, which ran just now. Whether what it wrote is ours now.
    ///
    /// # Safety
    /// As [`Self::vipt_before`].
    pub(super) unsafe fn vipt_behind(&mut self, pipe: Pipe, tracer: Recording<'_>) -> bool {
        let (Some(program), frames) = (self.hashes()[0], self.shared().space.frames()) else { return false };
        if !HERE.runs(frames) {
            return false;
        }
        let [x, y] = HERE.groups(tracer.level);
        let every = [x, y, 1];
        // SAFETY: the caller's, all the way down.
        unsafe {
            // (What Ray Reconstruction needs done to raw mirrors lies in a list of its own, and none is open behind that.)
            if !self.begin() {
                return false;
            }
            // MATTER precedes gather. Only these post-dispatch jobs consume its results.
            let reads_paths = matches!(
                program,
                hash::MOTION
                    | hash::HAZE
                    | hash::GLEAM_FILTER
                    | hash::GLEAM_RAW
                    | hash::GLEAM_BLUR
                    | hash::CONES
                    | hash::LAMP_TILES
                    | hash::SUN_LAST
            );
            if reads_paths && !self.vipt_needs_paths() {
                return false;
            }
            if program == hash::SUN_LAST {
                return std::mem::take(&mut self.vipt.sun) && self.vipt_sun(&tracer, [x, y], frames);
            }
            let jobs: &[(&'static str, [u32; 3])] = match program {
                hash::PANES | hash::PANES_RAW => &[("glassPut", every)],
                hash::WATERS => &[("waterPut", every)],
                hash::WATERS_RAW => &[("waterPutRaw", every)],
                hash::HAZE if HERE.split() => &[("farLamps", [16, 1, 1])],
                hash::HAZE => &[("farLamps", [16, 1, 1]), ("fogLight", every)],
                hash::MOTION => &[("putLight", every), ("putWaves", [x.div_ceil(2), y.div_ceil(2), 1])],
                hash::MATTER => &[("matter", every)],
                hash::GLEAM_FILTER => &[("putGleam", every)],
                hash::GLEAM_RAW => &[("putGleamRaw", every)],
                hash::GLEAM_BLUR => &[("putGleamB", every)],
                hash::CONES => &[("wideCone", every)],
                hash::PROBES | hash::TILES if HERE.split() => return false,
                hash::PROBES => &[("noProbes", [64, 32, 1])],
                hash::TILES => &[("noTiles", [1, 1, 1])],
                hash::LAMP_TILES => &[("lampsNone", [1, 1, 1]), ("lampsKnown", [16, 1, 1]), ("lampsTaken", [60, 34, 1])],
                _ => return false,
            };
            let made = self.vipt_beside(&tracer, pipe, program, jobs, Then::Theirs);
            if made && program == hash::TILES && vipt::pruning() {
                // Title::TILES u0/u1. bytes_at includes the raw view's byte shift.
                let views = [self.bytes_at(pipe, 1, 4), self.bytes_at(pipe, 1, 10)];
                let tiles = ClearedTiles { frame: frames, views };
                HERE.counts.count(&HERE.counts.tiles_zeroed);
                HERE.note_tiles(tiles);
                self.vipt.cleared = Some(Cleared::Tiles(tiles));
            } else if made && program == hash::PROBES && vipt::pruning() && settings::prune_probes() {
                HERE.counts.count(&HERE.counts.probes_marked);
                let marked = self.marked_probes(pipe, &tracer, frames);
                if let Some(Cleared::Probes(p)) = marked {
                    HERE.note_probes(p);
                }
                self.vipt.cleared = marked;
            }
            made
        }
    }

    /// Runs programs of ours on what the engine bound for its own. `false`: something it needs is not there, and none of them ran.
    unsafe fn vipt_beside(&mut self, tracer: &Tracer, pipe: Pipe, program: u64, jobs: &[(&'static str, [u32; 3])], then: Then) -> bool {
        let Some(beside) = tracer.beside(program) else { return false };
        // SAFETY: the caller's; a plan that stays, made with its signature; memory and programs that live until no list uses them.
        unsafe {
            if !self.arguments_of(pipe, &beside.signature, beside.plan) {
                return false;
            }
            let Some(list) = self.list() else { return false };
            self.set(None, 1, beside.world, Kind::Unordered, tracer.world_at());
            // (What the engine bound to write is no longer ready for it behind a list of its own, as the raw passes have it: the next dispatch wakes it,
            // and that is ours here.)
            self.tracker.restore_uavs();
            self.tracker.emit(&list);
            tracer::compute_is_seen(&list);
            let fast = settings::fast_barriers();
            for (i, (name, state, [x, y, z])) in beside.runs(jobs).enumerate() {
                if fast && i > 0 && !tracer::beside_the_last(name) {
                    tracer::next(&list);
                }
                self.mark(kind(name), || format!("VIPT {name}"));
                list.SetPipelineState(state);
                list.Dispatch(x, y, z);
                if !fast {
                    tracer::next(&list);
                }
            }
            if !(fast && then == Then::Ours) {
                tracer::compute_is_seen(&list);
            }
        }
        (self.state, self.worked) = (0, true);
        true
    }

    /// Bind our own signature and root arguments onto `list`.
    unsafe fn bind_ours(list: &ID3D12GraphicsCommandList7, tracer: &Tracer, scenes: &Scenes, words: &[u32; 16], pool: u64, shifts: u64) {
        // SAFETY: the caller's: the view heap is bound, which these programs index as the engine's own do; the scenes were found built.
        unsafe {
            list.SetComputeRootSignature(&tracer.signature);
            list.SetComputeRoot32BitConstants(root::WORDS, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootUnorderedAccessView(root::WORLD, tracer.world_at());
            list.SetComputeRootUnorderedAccessView(root::ORDERS, tracer.world_at());
            list.SetComputeRootUnorderedAccessView(root::POOL, pool);
            list.SetComputeRootShaderResourceView(root::SHIFTS, shifts);
            for i in 0..2 {
                list.SetComputeRootShaderResourceView(root::SCENES[i], scenes.at[i]);
                list.SetComputeRootUnorderedAccessView(root::INSTANCES[i], scenes.instances[i]);
            }
        }
    }

    /// Our own signature and what all programs with it are given. `from_ours`: preceded immediately by `vipt_beside(..., Then::Ours)`.
    unsafe fn vipt_ours(&mut self, tracer: &Tracer, scenes: &Scenes, words: &[u32; 16], from_ours: bool) -> Option<ID3D12GraphicsCommandList7> {
        // SAFETY: the caller's. (Structures that wait to be built are built now.)
        unsafe { self.traces() };
        self.release_for_write(None);
        let list = self.list()?;
        self.tracker.emit(&list);
        // (The engine's next dispatch sets all of its own again.)
        (self.state, self.worked) = (0, true);
        self.sets[1].anew(0);
        let r = self.shared();
        // SAFETY: the caller's: the view heap is bound, which these programs index as the engine's own do; the scenes were found built.
        unsafe {
            if from_ours && settings::fast_barriers() {
                tracer::next(&list);
            } else {
                tracer::compute_is_seen(&list);
            }
            Self::bind_ours(&list, tracer, scenes, words, r.rays.pool(), r.views.shifts_at());
        }
        Some(list)
    }

    /// Records steps of ours in that list, each with its time.
    unsafe fn vipt_steps(&mut self, tracer: &Tracer, list: &ID3D12GraphicsCommandList7, f: impl FnOnce(&mut Steps<'_>)) {
        f(&mut Steps::new(tracer, list, settings::fast_barriers(), &mut |name| self.mark(kind(name), || name.into())));
        tracer::compute_is_seen(list);
    }

    /// All the light of a frame: before the engine gathers its own.
    unsafe fn vipt_paths(&mut self, tracer: &Tracer, pipe: Pipe, program: u64, frames: u64) -> Result<(), String> {
        let r = self.shared();
        // SAFETY: the caller's, all the way down.
        unsafe {
            // (The gather reads the picture's depth, at the same entry in both.)
            let size = match self.says(pipe, 0, 94) {
                Some(Says::Shader { resource, .. }) => r.textures.get(resource.object).map(|t| [t.title.width as u32, t.title.height]),
                _ => None,
            };
            let size = size.ok_or("the depth of the picture is not found")?;
            let begins = HERE.begins(tracer.level, size, frames)?;
            let scenes = HERE.scenes(&r.rays, frames)?;
            if begins.anew {
                // Restart the tick and lay out surfaces at this picture's size before "begin". "forget" drops the history before tracing.
                let words = [(4, 0), (16, size[0]), (20, size[1])].map(|(at, value)| D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: tracer.world_at() + at, Value: value });
                let list = self.list().ok_or("no list to be had")?;
                tracer::compute_is_seen(&list);
                list.WriteBufferImmediate(words.len() as u32, words.as_ptr(), None);
            }
            let [x, y] = begins.groups;
            let every = [x, y, 1];
            let (surfaces, paint) = if program == hash::GATHER_B { ("gbufferFullB", "paintB") } else { ("gbufferFullA", "paintA") };
            if !self.vipt_beside(tracer, pipe, program, &[(surfaces, every), ("lampsSame", [8, 1, 1]), ("begin", [1, 1, 1]), (paint, every)], Then::Ours) {
                return Err("what the engine gathers its light with is not bound".into());
            }
            let active_rr = crate::render::dlss::last_was_rays() && crate::render::rr::on() && !crate::render::upscaler::by_anr();
            let split = HERE.split();
            let words = settings::words(begins.profile, scenes.second, split, settings::fixes());
            let words = settings::runtime_paths_words(
                settings::runtime_cut_words(settings::runtime_sun_reach(settings::runtime_words(words, active_rr), begins.profile), split),
                begins.profile,
            );
            // If recorded on the graphics queue, offload the self-contained `Steps::paths` chain onto Tequila's
            // dedicated `BESIDE` hardware `COMPUTE` queue (`Order::Beside`) so it overlaps subsequent graphics work.
            // Only lists reading the results wait for this signal.
            let hardware = r.lists.beside();
            let enabled = settings::async_queue();
            let listing = listing::on();
            let can_beside = !self.compute_queue && self.open.is_some() && hardware && enabled && !listing;
            let aside = can_beside.then(|| r.lists.open(true));
            if let Some(Ok(mut aside)) = aside {
                // Flush deferred builds inline. close refreshes the split token and drains notes
                // before we append Order::Beside to that same engine list.
                self.traces();
                let prev_name = self.open.as_ref().map_or(0, |o| o.name);
                self.close(false);
                aside.name = listing::number();
                aside.behind = prev_name;
                aside.vipt_paths = true;
                aside.list.SetDescriptorHeaps(&r.views.heaps());
                work::begins(&aside);
                let saved = self.open.replace(aside);
                debug_assert!(saved.is_none());
                let cmd = self.open.as_ref().unwrap().list.clone();
                Self::bind_ours(&cmd, tracer, &scenes, &words, r.rays.pool(), r.views.shifts_at());
                self.vipt_steps(tracer, &cmd, |steps| steps.paths(&words, [x, y], begins.anew));
                HERE.look_back(&r.device, &cmd, tracer, frames);
                let mut aside = self.open.take().unwrap();
                if let Some(clock) = clock::running() {
                    clock.close(&mut aside);
                }
                work::ends(&aside);
                trail::ends(&aside);
                match aside.list.Close() {
                    Ok(()) => {
                        crash::sent(&mut aside);
                        r.lists.send_beside(aside, self.token);
                        HERE.counts.count(&HERE.counts.paths_beside);
                        if !self.begin() {
                            return Err("VIPT could not reopen graphics after async paths".into());
                        }
                        return Ok(());
                    }
                    Err(e) => {
                        r.why(&format!("VIPT async paths list failed to close: {e}"));
                        r.lists.waste(aside);
                        if !self.begin() {
                            return Err(format!("VIPT async paths close failed ({e}) and graphics could not reopen"));
                        }
                        return Err(format!("VIPT async paths list failed to close: {e}"));
                    }
                }
            }
            static FALLBACKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            if FALLBACKS.fetch_add(1, Relaxed) < 3 {
                tracing::info!("VIPT paths fallback: compute={} open={} hardware={hardware} enabled={enabled} listing={listing} open_error={:?}",
                    self.compute_queue, self.open.is_some(), aside.and_then(Result::err));
            }
            let list = self.vipt_ours(tracer, &scenes, &words, true).ok_or("no list to be had")?;
            self.vipt_steps(tracer, &list, |steps| steps.paths(&words, [x, y], begins.anew));
            HERE.look_back(&r.device, &list, tracer, frames);
            if self.compute_queue {
                HERE.counts.count(&HERE.counts.paths_compute);
            } else {
                HERE.counts.count(&HERE.counts.paths_graphics);
            }
        }
        Ok(())
    }

    /// What windows and windscreens mirror, or the water.
    unsafe fn vipt_panes(&mut self, tracer: &Tracer, water: bool, groups: [u32; 2], frames: u64) -> bool {
        let r = self.shared();
        let scenes = match HERE.scenes(&r.rays, frames) {
            Ok(scenes) => scenes,
            Err(why) => {
                r.why(&format!("VIPT, glass and water: {why}"));
                // (What was taken over for them just now waits for nobody: [`Then::Ours`].)
                if let Some(list) = self.list() {
                    tracer::all_is_seen(&list);
                }
                return false;
            }
        };
        let profile = HERE.profile();
        let words = settings::pane_words(profile, scenes.second, HERE.split(), water, settings::fixes());
        let words = settings::runtime_water_words(settings::runtime_sun_reach(settings::runtime_words(words, false), profile), water);
        // SAFETY: the caller's.
        unsafe {
            let Some(list) = self.vipt_ours(tracer, &scenes, &words, true) else { return false };
            self.vipt_steps(tracer, &list, |steps| steps.panes(water, groups));
        }
        HERE.counts.count(if water { &HERE.counts.water } else { &HERE.counts.glass });
        true
    }

    /// The sun's shade over the engine's.
    unsafe fn vipt_sun(&mut self, tracer: &Tracer, groups: [u32; 2], frames: u64) -> bool {
        let r = self.shared();
        let Ok(scenes) = HERE.scenes(&r.rays, frames).inspect_err(|why| r.why(&format!("VIPT, the sun: {why}"))) else { return false };
        let active_rr = crate::render::dlss::last_was_rays() && crate::render::rr::on() && !crate::render::upscaler::by_anr();
        let profile = HERE.profile();
        let vanilla = settings::vanilla_sun();
        let mut words = settings::sun_words(profile, scenes.second, HERE.split(), HERE.seconds(), groups, settings::fixes());
        if vanilla {
            // VIPT's built-in zero-ray vanilla-sun path (`strength = 0.0`): copies vanilla shadow into `OFF_SUN`
            // for GI bounces and RR relief guides, skips `sunCompose` so the title's own sun shadows remain intact.
            words[4] = 0.0f32.to_bits();
        }
        let words = settings::runtime_sun_reach(settings::runtime_words(words, active_rr), profile);
        // SAFETY: the caller's.
        unsafe {
            let Some(list) = self.vipt_ours(tracer, &scenes, &words, false) else { return false };
            self.vipt_steps(tracer, &list, |steps| steps.sun(groups, !vanilla));
        }
        HERE.counts.count(&HERE.counts.sun);
        true
    }

    /// Identify lamp draws before binding targets. Paths reads and clears OFF_LOT
    /// while lampsDrawn writes OFF_LOT and OFF_PEN, so this may reopen the list.
    ///
    /// # Safety
    /// As Self::draw, with a list open and the engine's barriers told.
    pub(super) unsafe fn vipt_lamps(&mut self) -> Option<usize> {
        let pixel = self.hashes()[2]?;
        let kind_of = LAMPS.iter().position(|lamp| lamp.0 == pixel)?;
        // SAFETY: the caller has not captured a list handle or bound draw state yet.
        if HERE.runs(self.shared().space.frames()) && unsafe { self.vipt_needs_paths() } {
            Some(kind_of)
        } else {
            None
        }
    }

    /// Capture only draws whose targets and fixed state were successfully bound.
    ///
    /// # Safety
    /// As Self::draw, on the list prepared by Self::vipt_lamps.
    pub(super) unsafe fn vipt_lamps_drawn(&mut self, work: Work, kind_of: usize) {
        const COUNTS: (u8, u32) = (0, 22);
        let first = LAMPS[kind_of].1;
        let Some(tracer) = HERE.tracer() else { return };
        if !HERE.runs(self.shared().space.frames()) {
            return;
        }
        let (Work::Vertices { instances, .. } | Work::Indices { instances, .. }, Some(drawn)) = (work, &tracer.drawn) else {
            return self.shared().why("VIPT: lamps that are drawn in a way it does not know");
        };
        if !(1..=65536).contains(&instances) {
            return;
        }
        // SAFETY: the caller's, all the way down.
        unsafe {
            let Some(roots) = Pipe::Graphics.roots(self.ctx) else { return };
            for i in 0..4 {
                self.table(Pipe::Graphics, 0, i, &roots);
            }
            let (Some(a), Some(b)) = (roots.table_at(0), roots.table_at(1)) else { return };
            let (first, counts) = (self.bytes_of(0, b, first), self.bytes_of(0, a, COUNTS.1));
            if first == 0 || counts == 0 {
                return self.shared().why("VIPT: lamps that are drawn without their list");
            }
            let (table, shifts) = self.run(0, &SlotTable::new(&roots, false), &LAMP_RUNS[kind_of], &[], false);
            let table = self.r.views.card(table);
            // (Where each begins in its view: views begin on 16 bytes.)
            let words = [instances, kind_of as u32, (shifts & 3) << 2, shifts & 12, (counts % 16) as u32];
            self.release_for_write(None);
            let Some(list) = self.list() else { return };
            self.tracker.emit(&list);
            self.mark(kind("lampsDrawn"), || "VIPT lampsDrawn".into());
            (self.state, self.worked) = (0, true);
            self.sets[1].anew(0);
            list.SetComputeRootSignature(&drawn.signature);
            list.SetPipelineState(&drawn.state);
            list.SetComputeRoot32BitConstants(0, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootShaderResourceView(1, first);
            list.SetComputeRootShaderResourceView(2, counts & !15);
            list.SetComputeRootDescriptorTable(3, table);
            list.SetComputeRootUnorderedAccessView(4, tracer.world_at());
            list.SetComputeRootDescriptorTable(5, table);
            // (What these write is read behind the barriers of the passes that read it.)
            list.Dispatch(instances.div_ceil(64), 1, 1);
        }
        HERE.counts.count(&HERE.counts.lamps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_proven_probe_readers_have_a_bounded_range() {
        let reads = hash::OF_PROBES.map(|h| probe_reads(h, 5));
        assert_eq!(reads, [None, Some((13, 2)), None, None, None, Some((14, 5)), Some((15, 5)), None, Some((15, 10))]);
        assert_eq!(probe_reads(hash::OF_PROBES[8], u32::MAX), None);
    }

    #[test]
    fn only_whole_indirect_arguments_cleared_by_no_tiles() {
        let tiles = ClearedTiles { frame: 1, views: [Some((0x1004, 128)), Some((0x2000, 43))] };
        for offset in [0, 32, 64, 96] {
            assert!(tiles.contains(0x1004 + offset));
        }
        for at in [0, 0x1000, 0x1008, 0x1084, 0x2020] {
            assert!(!tiles.contains(at));
        }
        assert!(tiles.contains(0x2000));
        assert!(!tiles.skip(Some(hash::MIRROR_TRACES[0]), 0x1004, 2));
        assert!(!tiles.skip(Some(hash::PROBE_TRACE), 0x1004, 1));
    }

    /// Each kind of lamps finds its own list and pictures, at places of its own, at an address no other kind has: a recorder keeps what it made by that.
    #[test]
    fn vipt_lamps_of_each_kind_have_a_run_of_their_own() {
        for (run, &(_, _, lamps, (at, entry, shape))) in LAMP_RUNS.iter().zip(&LAMPS) {
            assert!(run.views.len() == 5 && run.views.windows(2).all(|w| w[0].0 < w[1].0) && run.views.iter().all(|v| v.0 < run.count));
            let of = |place| run.views.iter().find(|v| v.0 == place).unwrap().1;
            assert_eq!((of(0).slot, of(0).entry, of(0).shape, of(0).shift_index), (1, lamps, 11, 0));
            assert_eq!((of(at).slot, of(at).entry, of(at).shape), (1, entry, shape));
        }
        let at: [usize; 4] = std::array::from_fn(|i| std::ptr::from_ref(&LAMP_RUNS[i]) as usize);
        assert!(at.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn vipt_passes_are_told_apart_in_the_times() {
        let names = tracer::JOBS.iter().flat_map(|j| j.1).chain([&"lampsDrawn", &"VIPT begin", &"VIPT hints", &"VIPT aim"]);
        let mut kinds: Vec<u64> = names.map(|name| kind(name)).collect();
        kinds.sort_unstable();
        kinds.dedup();
        // (The passes of glass stand in two rows, and so do those of water, the gathers' "lampsSame" and "begin".)
        let mut all: Vec<_> = tracer::JOBS.iter().flat_map(|j| j.1).collect();
        all.sort_unstable();
        all.dedup();
        assert_eq!(kinds.len(), all.len() + 4);
        assert!(kinds.iter().all(|k| *k >= NOTHING));
    }
}
