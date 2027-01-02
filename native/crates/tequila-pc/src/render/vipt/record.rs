//! The recorder's part of [`super::super::vipt`]: which of the engine's dispatches ours stand before or behind.
//!
//! Before one of them ours take over what the engine gave it: where the frame's materials and structures are, its lamps, sun and sky, what the
//! picture shows. The final gather of its light probes is where a frame's paths are made. Behind the passes that hand light on to the final shading
//! ours is put where that reads it. Until ours is there the engine's own stays: nothing is taken away that is not replaced in the same frame.
use super::super::vipt::{
    Tracer, HERE, Recording, Scenes,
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
    /// The lamps, the sun and the sky.
    lights: bool,
    /// What the engine's passes for the sun's shade read.
    sun: bool,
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
                    // Always record the engine's producer AND consumers. Parallel lists
                    // can straddle a toggle. noProbes/noTiles cull work on the GPU
                    // through the same inputs the engine tests, in submission order.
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
                    self.vipt_beside(&tracer, pipe, program, &[(name, ONCE)], Then::Theirs);
                    None
                }
                hash::SUN_FIRST => {
                    self.vipt.sun = HERE.runs(frames) && self.vipt_beside(&tracer, pipe, program, &[("sunInputs", ONCE)], Then::Theirs);
                    None
                }
                hash::GATHER_A | hash::GATHER_B => {
                    if !std::mem::replace(&mut self.vipt.gathered, true) {
                        let made = self.vipt_paths(&tracer, pipe, program, frames);
                        HERE.gathered(frames, made);
                    }
                    None
                }
                hash::PANES | hash::PANES_RAW if HERE.runs(frames) => {
                    let [x, y] = HERE.groups(tracer.level);
                    let made = self.vipt_beside(&tracer, pipe, program, &[("glassInputs", [x, y, 1])], Then::Ours) && self.vipt_panes(&tracer, false, [x, y], frames);
                    made.then_some(tracer)
                }
                hash::PANES | hash::PANES_RAW => None,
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
            self.vipt_beside(&tracer, pipe, program, jobs, Then::Theirs)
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
            tracer::all_is_seen(&list);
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
                tracer::all_is_seen(&list);
            }
        }
        (self.state, self.worked) = (0, true);
        true
    }

    /// Our own signature and what all programs with it are given.
    unsafe fn vipt_ours(&mut self, tracer: &Tracer, scenes: &Scenes, words: &[u32; 16]) -> Option<ID3D12GraphicsCommandList7> {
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
            tracer::all_is_seen(&list);
            list.SetComputeRootSignature(&tracer.signature);
            list.SetComputeRoot32BitConstants(root::WORDS, words.len() as u32, words.as_ptr().cast(), 0);
            list.SetComputeRootUnorderedAccessView(root::WORLD, tracer.world_at());
            list.SetComputeRootUnorderedAccessView(root::ORDERS, tracer.world_at());
            list.SetComputeRootUnorderedAccessView(root::POOL, r.rays.pool());
            list.SetComputeRootShaderResourceView(root::SHIFTS, r.views.shifts_at());
            for i in 0..2 {
                list.SetComputeRootShaderResourceView(root::SCENES[i], scenes.at[i]);
                list.SetComputeRootUnorderedAccessView(root::INSTANCES[i], scenes.instances[i]);
            }
        }
        Some(list)
    }

    /// Records steps of ours in that list, each with its time.
    unsafe fn vipt_steps(&mut self, tracer: &Tracer, list: &ID3D12GraphicsCommandList7, f: impl FnOnce(&mut Steps<'_>)) {
        f(&mut Steps::new(tracer, list, settings::fast_barriers(), &mut |name| self.mark(kind(name), || name.into())));
        tracer::all_is_seen(list);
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
                let words = [(4, 0), (16, size[0]), (20, size[1])].map(|(at, Value)| D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: tracer.world_at() + at, Value });
                let list = self.list().ok_or("no list to be had")?;
                tracer::all_is_seen(&list);
                list.WriteBufferImmediate(words.len() as u32, words.as_ptr(), None);
            }
            let [x, y] = begins.groups;
            let every = [x, y, 1];
            let (surfaces, paint) = if program == hash::GATHER_B { ("gbufferFullB", "paintB") } else { ("gbufferFullA", "paintA") };
            if !self.vipt_beside(tracer, pipe, program, &[(surfaces, every), ("lampsSame", [4, 1, 1]), ("begin", [1, 1, 1]), (paint, every)], Then::Ours) {
                return Err("what the engine gathers its light with is not bound".into());
            }
            let words = settings::words(begins.profile, scenes.second, HERE.split(), settings::fixes());
            let list = self.vipt_ours(tracer, &scenes, &words).ok_or("no list to be had")?;
            self.vipt_steps(tracer, &list, |steps| steps.paths(&words, [x, y], begins.anew));
            HERE.look_back(&r.device, &list, tracer, frames);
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
        let words = settings::pane_words(HERE.profile(), scenes.second, HERE.split(), water, settings::fixes());
        // SAFETY: the caller's.
        unsafe {
            let Some(list) = self.vipt_ours(tracer, &scenes, &words) else { return false };
            self.vipt_steps(tracer, &list, |steps| steps.panes(water, groups));
        }
        HERE.counts.count(if water { &HERE.counts.water } else { &HERE.counts.glass });
        true
    }

    /// The sun's shade over the engine's.
    unsafe fn vipt_sun(&mut self, tracer: &Tracer, groups: [u32; 2], frames: u64) -> bool {
        let r = self.shared();
        let Ok(scenes) = HERE.scenes(&r.rays, frames).inspect_err(|why| r.why(&format!("VIPT, the sun: {why}"))) else { return false };
        let words = settings::sun_words(HERE.profile(), scenes.second, HERE.split(), HERE.seconds(), groups, settings::fixes());
        // SAFETY: the caller's.
        unsafe {
            let Some(list) = self.vipt_ours(tracer, &scenes, &words) else { return false };
            self.vipt_steps(tracer, &list, |steps| steps.sun(groups));
        }
        HERE.counts.count(&HERE.counts.sun);
        true
    }

    /// Before a draw of the engine's that is of lamps, each as a body of its own: they are taken down for our rays, which know none of them. (Its lists of
    /// tiles do not have these.)
    ///
    /// # Safety
    /// As [`Self::draw`], with a list open and the engine's barriers told, before the draw's arguments are set.
    pub(super) unsafe fn vipt_lamps(&mut self, work: Work) {
        const COUNTS: (u8, u32) = (0, 22);
        let Some(pixel) = self.hashes()[2] else { return };
        let Some((kind_of, &(_, first, ..))) = LAMPS.iter().enumerate().find(|(_, l)| l.0 == pixel) else { return };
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
