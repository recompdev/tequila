//! The shadows of the sun and of the lamps raw to DLSS Ray Reconstruction while that makes the pictures, and as before otherwise
//! (`LARP_RAW_SHADOWS`: `sun` for the sun's alone, anything else but `0` or `off` for both; not set: neither).
//!
//! Ray Reconstruction averages the noise of single rays over the frames by itself, but takes for part of the scene what a filter in front of it has
//! smeared over several pixels. So while it works, the programs of these shadows run in another form ([`super::pack::RAW_SHADOWS`]): traces with no
//! history and no filter, which write the final targets, and the passes that would only blur and copy after them are left out. When it does not (off
//! in the settings, another upscaler, the frames DLSS makes alone), the programs run as before.
//!
//! The engine makes each of the two shadows with a chain of dispatches, traces first, one or two blurs last ([`Chain`]). A chain goes one way, and
//! which is asked anew at each. All the raw programs are made at the start, and before play as the engine's are ([`wanted`]).
//!
//! From Tequila's `crates/larp-gpu/src/raw_shadows.rs`, which has it from NEAT v0.2.0 (clemthohere/NEAT-Xbox-compatibility-layer, GPL-3.0-or-later).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::*};

use super::pack::RAW_SHADOWS;
use super::programs::Programs;

/// Which of them go raw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Off,
    Sun,
    Both,
}

impl Mode {
    /// By what `LARP_RAW_SHADOWS` says.
    fn of(value: Option<&str>) -> Mode {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            None | Some("" | "0" | "off" | "false" | "no") => Mode::Off,
            Some("sun") => Mode::Sun,
            Some(_) => Mode::Both,
        }
    }

    fn covers(self, group: Group) -> bool {
        self == Mode::Both || self == Mode::Sun && group == Group::Sun
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let mode = Mode::of(std::env::var("LARP_RAW_SHADOWS").ok().as_deref());
        let what = match mode {
            Mode::Off => return mode,
            Mode::Sun => "the sun's raw while Ray Reconstruction makes the pictures, the lamps' as before (LARP_RAW_SHADOWS=sun)",
            Mode::Both => "the sun's and the lamps' raw while Ray Reconstruction makes the pictures, as before otherwise",
        };
        tracing::info!("raw shadows: {what}");
        mode
    })
}

/// Whether any are to go raw.
#[inline]
pub(super) fn asked() -> bool {
    mode() != Mode::Off
}

fn leaves_of(value: Option<&str>) -> bool {
    !value.is_some_and(|v| v.trim() == "0" || v.trim().eq_ignore_ascii_case("off"))
}

/// What the raw traces of the sun are told of leaves close by (in the first of the engine's constants, which they read for nothing else): whether
/// their pictures say where they have holes (`LARP_SUN_LEAF_SHADOWS`; `0` or `off`: they are solid).
fn leaves() -> u32 {
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| {
        let on = leaves_of(std::env::var("LARP_SUN_LEAF_SHADOWS").ok().as_deref());
        tracing::info!("raw shadows: leaves close by are {} for the sun", if on { "looked through where they have holes" } else { "solid (LARP_SUN_LEAF_SHADOWS)" });
        on
    });
    on.into()
}

// ---- Whether Ray Reconstruction cleans the frame that is recorded ------------------------------------------------------------------------------

/// The frame it last made; nought since DLSS made one alone.
static LAST_FRAME: AtomicU64 = AtomicU64::new(0);

/// The picture of frame `now` was made: by Ray Reconstruction, or by something else.
pub(super) fn took(by_rays: bool, now: u64) {
    LAST_FRAME.store(if by_rays { now.max(1) } else { 0 }, Relaxed);
}

/// `LARP_RR_FRESH_FRAMES`: for so many frames the surfaces that were drawn still count.
fn fresh_frames() -> u64 {
    const MOST: u64 = 4;
    static LIMIT: OnceLock<u64> = OnceLock::new();
    *LIMIT.get_or_init(|| std::env::var("LARP_RR_FRESH_FRAMES").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(MOST).clamp(1, MOST))
}

/// Whether it will make the picture of frame `now`, as far as that can be known: it made the one before (`last`), and the surfaces it wants were
/// `drawn`. In doubt it will not: raw shadows without it are grain, and smooth ones with it only a little softer. (The lists of a frame can be
/// recorded before the one ahead of it is shown, so one frame more is let pass. The other upscalers do not say that they took over: `last` stands
/// still then.)
fn goes_on(now: u64, last: u64, drawn: Option<u64>, limit: u64) -> bool {
    let within = |frame: u64, limit: u64| now.saturating_sub(frame) <= limit;
    last != 0 && within(last, 2) && drawn.is_some_and(|frame| within(frame, limit))
}

// ---- The programs ------------------------------------------------------------------------------------------------------------------------------

/// The shadows that go raw, each made by a chain of programs of its own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Group {
    Sun,
    Lamps,
}

/// Every program of the two chains, whose it is, its place there, and whether it has a raw form. The sun's three traces are at half, a quarter and an
/// eighth of the rays, the lamps' four at an eighth, a quarter, half and all of them. The sun's two blurs run raw instead of being left out: they
/// pass everything on as it is but skin, which they smooth for the engine's own pass for that.
const PROGRAMS: [(u64, Group, Part, bool); 17] = [
    (0xffd9_788b_a9fe_c033, Group::Sun, Part::Trace, true),
    (0x693d_1d78_7d4a_22eb, Group::Sun, Part::Trace, true),
    (0x7ec1_22fc_9eed_f367, Group::Sun, Part::Trace, true),
    (0xc256_ba4a_5ae0_7ebe, Group::Sun, Part::First, true),
    (0x58ea_f4a1_7110_2e0a, Group::Sun, Part::Last, true),
    // (Makes the blur's radius wider, three times.)
    (0x7f28_08ba_4a8c_e8ad, Group::Sun, Part::Skip, false),
    (0x96cc_b14e_f981_fd85, Group::Lamps, Part::Trace, true),
    (0x0e64_f14f_ae06_0d04, Group::Lamps, Part::Trace, true),
    (0x002e_93a6_cc2a_a355, Group::Lamps, Part::Trace, true),
    (0xdbdb_f362_9872_7135, Group::Lamps, Part::Trace, true),
    // (The two forms of their blur: of numbers as they are, and packed.)
    (0xb1eb_5db3_61c1_0621, Group::Lamps, Part::SkipLast, true),
    (0xc078_2359_1d4c_66c0, Group::Lamps, Part::Last, true),
    (0x07c9_3bfb_77fe_cebb, Group::Lamps, Part::Packed, false),
    (0x2818_f3c9_10f7_4e70, Group::Lamps, Part::Skip, false),
    (0x0354_6d9c_50d8_2518, Group::Lamps, Part::Skip, false),
    (0x2f01_0181_4913_d7df, Group::Lamps, Part::Skip, false),
    // (Clears what the blur was told.)
    (0x16a2_99aa_a23d_8bfb, Group::Lamps, Part::SkipAfter, false),
];

impl Group {
    const ALL: [Group; 2] = [Group::Sun, Group::Lamps];

    /// Its programs that have a raw form.
    fn hashes(self) -> impl Iterator<Item = u64> {
        PROGRAMS.into_iter().filter(move |p| p.1 == self && p.3).map(|p| p.0)
    }

    fn name(self) -> &'static str {
        match self {
            Group::Sun => "the sun's shadows",
            Group::Lamps => "the lamps' shadows",
        }
    }

    fn run(self) -> &'static Run {
        static RUN: [Run; 2] = [Run::new(), Run::new()];
        &RUN[self as usize]
    }
}

/// All there are.
#[cfg(test)]
pub(super) fn all() -> Vec<(u64, u8)> {
    Group::ALL.into_iter().flat_map(Group::hashes).map(|hash| (hash, RAW_SHADOWS)).collect()
}

/// The raw programs to be made at the start, by hash and form.
pub(super) fn wanted() -> Vec<(u64, u8)> {
    Group::ALL.into_iter().filter(|group| mode().covers(*group)).flat_map(Group::hashes).map(|hash| (hash, RAW_SHADOWS)).collect()
}

/// The place of a program in its group's chain.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    /// A trace with a raw version; begins a chain.
    Trace,
    /// Packed lamp trace (`07c93bfb77fecebb`): disables post-pass skipping for its chain so
    /// packed helpers and `c0782359` still run (while `c0782359` may still use its raw program).
    Packed,
    /// A pass of the engine's between traces and blur that has no raw form: left out while raw.
    Skip,
    /// The sun's blur along the rows (`c256ba4a5ae07ebe`): runs its raw program (skin-only bilateral
    /// pre-filter + raw passthrough for non-SSS) and pins the chain state for [`Part::Last`] so a
    /// split-list RR toggle between blur X and blur Y never mixes raw and game blurs.
    First,
    /// A final blur skipped in raw mode (`b1eb5db361c10621`), ending the chain (`Chain::Over`).
    /// Retains its raw program as fallback when post-pass skipping is off.
    SkipLast,
    /// A final blur that is not skipped (`58eaf4a171102e0a`, `c07823591d4c66c0`), ending the
    /// chain and using its raw program when raw.
    Last,
    /// A pass of the engine's that cleans up right after the final blur (`16a299aaa23d8bfb`), skipped when
    /// the chain is raw with post-pass skipping active.
    SkipAfter,
}

impl Part {
    /// Whether this pass can be left out when its chain runs raw.
    fn skippable(self) -> bool {
        matches!(self, Part::Skip | Part::SkipLast | Part::SkipAfter)
    }

    fn of(hash: u64) -> Option<(Group, Part)> {
        PROGRAMS.iter().find(|p| p.0 == hash).map(|p| (p.1, p.2))
    }
}

/// Both ordinary and raw local-light traces consume the card's culled tile list.
pub(super) fn lamp_trace(hash: u64) -> bool {
    matches!(Part::of(hash), Some((Group::Lamps, Part::Trace | Part::Packed)))
}

/// What a group's programs did in this run.
struct Run {
    /// How its last chain went ([`AS_BEFORE`], [`RAW`] or [`RAW_PACKED`]); nought before the first.
    last: AtomicU8,
    /// What the last [`Part::First`] went by, for its [`Part::Last`]: a change between the two never mixes a raw blur with the engine's, though they
    /// may be in lists of their own.
    blur: AtomicU8,
    changes: AtomicU64,
}

const AS_BEFORE: u8 = 1;
const RAW: u8 = 2;
const RAW_PACKED: u8 = 3;

impl Run {
    const fn new() -> Run {
        Run { last: AtomicU8::new(0), blur: AtomicU8::new(0), changes: AtomicU64::new(0) }
    }

    fn encode(raw: bool, skip_post: bool) -> u8 {
        match (raw, skip_post) {
            (false, _) => AS_BEFORE,
            (true, true) => RAW,
            (true, false) => RAW_PACKED,
        }
    }

    /// Whether raw, and whether what can be left out is.
    fn decode(code: u8) -> (bool, bool) {
        (matches!(code, RAW | RAW_PACKED), code == RAW)
    }

    /// How a part goes that has no trace before it in its list.
    fn last_for(&self, part: Part) -> (bool, bool) {
        let first = if part == Part::Last { self.blur.load(Acquire) } else { 0 };
        Self::decode(if first != 0 { first } else { self.last.load(Relaxed) })
    }

    /// A chain begins, `raw` or not.
    fn begins(&self, group: Group, raw: bool, skip_post: bool) -> bool {
        let before = self.last.swap(Self::encode(raw, skip_post), Relaxed);
        if before == 0 || (before != AS_BEFORE) != raw {
            let changes = self.changes.fetch_add(1, Relaxed) + 1;
            if changes <= 10 || changes.is_multiple_of(100) {
                tracing::info!(changes, "{}: {}", group.name(), if raw { "raw, Ray Reconstruction cleans them" } else { "as before" });
            }
        }
        raw
    }
}

/// How the programs of one group's shadows go that a list runs now.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Chain {
    /// None ran yet.
    #[default]
    Before,
    /// The chain is on its way: whether raw, and whether skippable post-passes are skipped.
    Runs { raw: bool, skip_post: bool },
    /// Its last blur ran (or was skipped): whether raw, and whether post-passes (including
    /// `SkipAfter`) are skipped.
    Over { raw: bool, skip_post: bool },
}

impl Chain {
    /// Checks whether `part` should be skipped before anything is set for it. Mutates the chain only when
    /// returning `true`; returning `false` leaves `self` unchanged so [`Self::step`]
    /// advances it exactly once.
    fn try_skip(self, part: Part, last: impl FnOnce() -> (bool, bool)) -> (Chain, bool) {
        if !part.skippable() {
            return (self, false);
        }
        let (raw, skip_post) = match (self, part) {
            (Chain::Runs { raw, skip_post }, _) => (raw, skip_post),
            (Chain::Over { raw, skip_post }, Part::SkipLast | Part::SkipAfter) => (raw, skip_post),
            (Chain::Before | Chain::Over { .. }, _) => last(),
        };
        if !(raw && skip_post) {
            return (self, false);
        }
        let next = if matches!(part, Part::SkipLast | Part::SkipAfter) {
            Chain::Over { raw: true, skip_post: true }
        } else {
            Chain::Runs { raw: true, skip_post: true }
        };
        (next, true)
    }

    /// The chain once `part` runs, and whether that goes raw. A trace that begins a chain asks
    /// `decide`; a blur/helper with no trace before it in its list goes as the `last` chain did,
    /// whose traces it most likely follows. A last blur or cleanup run after a last blur keeps
    /// the way: the same one run again (its dispatch was dropped, or comes in parts), the lamps'
    /// second form after the first, or `16a2_99aa` right after `b1eb_5db3`.
    fn step(self, part: Part, decide: impl FnOnce() -> bool, last: impl FnOnce() -> (bool, bool)) -> (Chain, bool) {
        let (raw, skip_post) = match (self, part) {
            (Chain::Runs { raw, .. }, Part::Packed) => (raw, false),
            (_, Part::Packed) => (decide(), false),
            (Chain::Runs { raw, skip_post }, _) => (raw, skip_post),
            (Chain::Over { raw, skip_post }, Part::Last | Part::SkipLast | Part::SkipAfter) => (raw, skip_post),
            (_, Part::Trace) => (decide(), true),
            (_, Part::Skip | Part::First | Part::SkipLast | Part::Last | Part::SkipAfter) => last(),
        };
        let next = if matches!(part, Part::Last | Part::SkipLast | Part::SkipAfter) {
            Chain::Over { raw, skip_post }
        } else {
            Chain::Runs { raw, skip_post }
        };
        (next, raw)
    }
}

// ---- The chains of a recorder --------------------------------------------------------------------------------------------------------------------

/// How the shadows go that a recorder makes now: the chain of each group, apart, for the engine may run both in one list.
///
/// The chains of one frame differ only where what [`goes_on`] says changes while its lists are recorded, and only for that frame: a raw blur passes
/// on what the engine's traces left, and the engine's blurs raw rays as it does its own.
#[derive(Default)]
pub(super) struct Chains([Chain; 2]);

/// What to do for a dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Does {
    AsBefore,
    Nothing,
    /// The raw form; the first word of the engine's constants for it, if it is told something there.
    Raw(Option<u32>),
    /// The usual one, told to leave its rays raw ([`super::recorder::lamp_history`]): it has no other form.
    Told,
}

impl Chains {
    /// The engine's segment is over.
    pub(super) fn anew(&mut self) {
        self.0 = Default::default();
    }

    /// What to do for a dispatch of `hash` in frame `now`.
    #[inline]
    pub(super) fn does(&mut self, hash: u64, programs: &Programs, now: u64) -> Does {
        let Some((group, part)) = Part::of(hash).filter(|(group, _)| mode().covers(*group)) else { return Does::AsBefore };
        let decide = |group: Group| {
            let there = || group.hashes().all(|hash| programs.second(hash, RAW_SHADOWS).is_some());
            super::rr::on() && goes_on(now, LAST_FRAME.load(Relaxed), super::rr::surfaces_drawn(), fresh_frames()) && there()
        };
        match self.next(group, part, group.run(), decide) {
            None => Does::Nothing,
            Some(true) if group.hashes().any(|h| h == hash) => Does::Raw((group == Group::Sun && part == Part::Trace).then(leaves)),
            Some(true) if part == Part::Packed => Does::Told,
            Some(_) => Does::AsBefore,
        }
    }

    /// The chain of `group` goes on with `part`: whether that is raw. `None`: it is left out.
    fn next(&mut self, group: Group, part: Part, run: &Run, decide: impl FnOnce(Group) -> bool) -> Option<bool> {
        let chain = &mut self.0[group as usize];
        let (next, skipped) = chain.try_skip(part, || run.last_for(part));
        *chain = next;
        if skipped {
            return None;
        }
        let begins = || run.begins(group, decide(group), part != Part::Packed);
        let (next, raw) = chain.step(part, begins, || run.last_for(part));
        *chain = next;
        match part {
            Part::Packed if raw => _ = run.last.compare_exchange(RAW, RAW_PACKED, Relaxed, Relaxed),
            Part::First => {
                let skip_post = matches!(next, Chain::Runs { skip_post: true, .. });
                run.blur.store(Run::encode(raw, skip_post), Release);
            }
            Part::Last => run.blur.store(0, Release),
            _ => {}
        }
        Some(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a dispatch does.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Action {
        /// It is left out.
        Skipped,
        /// It runs, raw or not.
        Run(bool),
    }

    /// Runs `parts` of one group in one list through `try_skip`, then `step`.
    fn run_dispatch(parts: &[Part], answers: &[bool], last: (bool, bool)) -> Vec<Action> {
        let mut answers = answers.iter();
        let mut chain = Chain::default();
        let went = parts
            .iter()
            .map(|&part| {
                let (next, skipped) = chain.try_skip(part, || last);
                chain = next;
                if skipped {
                    return Action::Skipped;
                }
                let (next, raw) = chain.step(part, || *answers.next().expect("asked once a chain"), || last);
                chain = next;
                Action::Run(raw)
            })
            .collect();
        assert!(answers.next().is_none(), "every answer was asked for");
        went
    }

    #[test]
    fn sun_chain_skips_dilate_and_runs_raw_blurs_when_raw() {
        use Action::{Run, Skipped};
        use Part::{First, Last, Skip, Trace};
        let frame = [Trace, Trace, Trace, Skip, Skip, Skip, First, Last];
        assert_eq!(
            run_dispatch(&frame, &[true], (false, false)),
            [Run(true), Run(true), Run(true), Skipped, Skipped, Skipped, Run(true), Run(true)]
        );
        assert_eq!(run_dispatch(&frame, &[false], (true, true)), [Run(false); 8]);

        // Two frames in one list: raw then non-raw; repeated Last does not ask anew.
        let two = [Trace, Skip, First, Last, Last, Trace, Skip, First, Last];
        assert_eq!(
            run_dispatch(&two, &[true, false], (false, false)),
            [Run(true), Skipped, Run(true), Run(true), Run(true), Run(false), Run(false), Run(false), Run(false)]
        );
    }

    #[test]
    fn lamps_unpacked_chain_skips_all_seven_post_passes_when_raw() {
        use Action::{Run, Skipped};
        use Part::{Skip, SkipAfter, SkipLast, Trace};
        let frame = [
            Trace, Trace, Trace, Trace, // 96cc, 0e64, 002e, dbdb
            Skip, Skip, Skip, Skip, Skip, // 2818, 3x 0354, 2f01
            SkipLast,  // b1eb5db3
            SkipAfter, // 16a299aa
        ];
        assert_eq!(
            run_dispatch(&frame, &[true], (false, false)),
            [Run(true), Run(true), Run(true), Run(true), Skipped, Skipped, Skipped, Skipped, Skipped, Skipped, Skipped]
        );
        assert_eq!(run_dispatch(&frame, &[false], (true, true)), [Run(false); 11]);

        // Next frame starts with Trace and asks anew.
        let two = [Trace, Skip, SkipLast, SkipAfter, Trace, Skip, SkipLast, SkipAfter];
        assert_eq!(
            run_dispatch(&two, &[true, false], (false, false)),
            [Run(true), Skipped, Skipped, Skipped, Run(false), Run(false), Run(false), Run(false)]
        );
    }

    #[test]
    fn packed_sentinel_disables_post_pass_skipping_while_keeping_c0782359_raw() {
        use Action::Run;
        use Part::{Last, Packed, Skip, SkipAfter, SkipLast, Trace};
        // Packed trace starts the chain: helpers and 16a299aa run; c0782359 still uses raw PSO.
        let packed = [Packed, Skip, Skip, Skip, Skip, Skip, Last, SkipAfter];
        assert_eq!(run_dispatch(&packed, &[true], (true, true)), [Run(true); 8]);
        assert_eq!(run_dispatch(&packed, &[false], (true, true)), [Run(false); 8]);

        // Packed trace after an unpacked trace in the same chain: disables skip_post without re-asking.
        let mixed = [Trace, Packed, Skip, SkipLast, Last, SkipAfter];
        assert_eq!(run_dispatch(&mixed, &[true], (false, false)), [Run(true); 6]);
    }

    #[test]
    fn split_list_post_passes_follow_last_chain_state() {
        use Action::{Run, Skipped};
        use Part::{First, Last, Skip, SkipAfter, SkipLast, Trace};
        // Raw unpacked from previous list -> Skip/SkipLast/SkipAfter skipped, First/Last run raw.
        assert_eq!(run_dispatch(&[Skip, First, Last], &[], (true, true)), [Skipped, Run(true), Run(true)]);
        assert_eq!(run_dispatch(&[SkipLast, SkipAfter], &[], (true, true)), [Skipped; 2]);
        assert_eq!(run_dispatch(&[SkipAfter], &[], (true, true)), [Skipped]);
        assert_eq!(
            run_dispatch(&[First, Last, Trace, First, Last], &[false], (true, true)),
            [Run(true), Run(true), Run(false), Run(false), Run(false)]
        );

        // Non-raw from previous list -> run normally.
        assert_eq!(run_dispatch(&[Skip, First, Last], &[], (false, false)), [Run(false); 3]);
        assert_eq!(run_dispatch(&[SkipLast, SkipAfter], &[], (false, false)), [Run(false); 2]);
        assert_eq!(run_dispatch(&[SkipAfter], &[], (false, false)), [Run(false)]);

        // Raw packed from previous list -> do not skip helpers, keep Last raw.
        assert_eq!(run_dispatch(&[Skip, Last, SkipAfter], &[], (true, false)), [Run(true); 3]);
    }

    #[test]
    fn both_groups_raw_skip_ten_passes_a_frame_and_thin_two() {
        use Part::{First, Last, Skip, SkipAfter, SkipLast, Trace};
        let sun = [Trace, Skip, Skip, Skip, First, Last];
        let lamps = [Trace, Skip, Skip, Skip, Skip, Skip, SkipLast, SkipAfter];
        let went = |parts: &[Part]| run_dispatch(parts, &[true], (false, false));
        let count = |parts: &[Part], what: Action| went(parts).iter().filter(|&&a| a == what).count();
        assert_eq!(count(&sun, Action::Skipped) + count(&lamps, Action::Skipped), 10);
        assert_eq!(went(&sun)[4..], [Action::Run(true), Action::Run(true)]);
    }

    #[test]
    fn larp_raw_shadows_names_the_groups() {
        for (value, mode) in [
            (None, Mode::Off),
            (Some(""), Mode::Off),
            (Some("false"), Mode::Off),
            (Some("no"), Mode::Off),
            (Some("1"), Mode::Both),
            (Some("both"), Mode::Both),
            (Some("on"), Mode::Both),
            (Some("lamps"), Mode::Both),
            (Some("0"), Mode::Off),
            (Some(" 0 "), Mode::Off),
            (Some("off"), Mode::Off),
            (Some("OFF"), Mode::Off),
            (Some("sun"), Mode::Sun),
            (Some("Sun "), Mode::Sun),
        ] {
            assert_eq!(Mode::of(value), mode, "{value:?}");
        }
        let covered = |mode: Mode| Group::ALL.map(|group| mode.covers(group));
        assert_eq!(covered(Mode::Off), [false, false]);
        assert_eq!(covered(Mode::Sun), [true, false]);
        assert_eq!(covered(Mode::Both), [true, true]);
    }

    #[test]
    fn larp_sun_leaf_shadows_parses_env_values() {
        for (value, expected) in [
            (None, true),
            (Some(""), true),
            (Some("1"), true),
            (Some("on"), true),
            (Some("true"), true),
            (Some("0"), false),
            (Some(" 0 "), false),
            (Some("off"), false),
            (Some("OFF"), false),
            (Some(" Off "), false),
        ] {
            assert_eq!(leaves_of(value), expected, "{value:?}");
        }
    }

    #[test]
    fn raw_input_waits_for_a_frame_by_ray_reconstruction_and_a_fresh_gbuffer() {
        // It took the frame before, and the G-buffer is this frame's.
        assert!(goes_on(100, 99, Some(100), 4));
        // Nothing yet, or DLSS SR took the last frame (no RR at all: never raw).
        assert!(!goes_on(100, 0, Some(100), 4));
        assert!(!goes_on(100, 0, None, 4));
        // Another upscaler took over without a word.
        assert!(goes_on(100, 98, Some(100), 4) && !goes_on(100, 97, Some(100), 4));
        // The limit `gather` falls back by, and no G-buffer at all.
        assert!(goes_on(100, 99, Some(96), 4) && !goes_on(100, 99, Some(95), 4));
        assert!(!goes_on(100, 99, None, 4));
        // Noted by another thread after `now` was read.
        assert!(goes_on(100, 101, Some(101), 4));
    }

    #[test]
    fn a_change_between_the_sun_s_two_blurs_waits_for_the_next_chain() {
        use Part::{First, Last, Trace};
        let run = Run::new();
        let at = |chains: &mut Chains, part, on| chains.next(Group::Sun, part, &run, |_| on);
        for on in [true, false] {
            let (mut one, mut other) = (Chains::default(), Chains::default());
            assert_eq!([Trace, First].map(|part| at(&mut one, part, on)), [Some(on); 2]);
            run.last.store(if on { AS_BEFORE } else { RAW }, Relaxed);
            assert_eq!(at(&mut other, Last, !on), Some(on));
            assert_eq!(run.blur.load(Relaxed), 0);
        }
    }

    #[test]
    fn the_sun_and_the_lamps_chain_apart() {
        use Part::{First, Last, Skip, SkipAfter, SkipLast, Trace};
        let (mut chains, runs, mut asked) = (Chains::default(), [Run::new(), Run::new()], Vec::new());
        let parts = [
            (Group::Sun, Trace),
            (Group::Lamps, Trace),
            (Group::Sun, Skip),
            (Group::Lamps, Skip),
            (Group::Sun, First),
            (Group::Lamps, SkipLast),
            (Group::Sun, Last),
            (Group::Lamps, SkipAfter),
        ];
        let went = parts.map(|(group, part)| {
            chains.next(group, part, &runs[group as usize], |group| {
                asked.push(group);
                group == Group::Sun
            })
        });
        assert_eq!(went, [Some(true), Some(false), None, Some(false), Some(true), Some(false), Some(true), Some(false)]);
        assert_eq!(asked, [Group::Sun, Group::Lamps]);
    }

    /// (`TEQUILA_TEST_PACK`.)
    #[test]
    fn the_pack_has_every_raw_form() {
        let file = super::super::pack::tests::real();
        if !file.exists() {
            return;
        }
        let pack = super::super::pack::Pack::open(&file).unwrap();
        for hash in Group::ALL.into_iter().flat_map(Group::hashes) {
            let form = pack.second(hash, super::super::desc::Stage::Compute, RAW_SHADOWS).unwrap_or_else(|| panic!("{hash:016x}"));
            assert!(form.is_ok(), "{hash:016x}");
        }
    }
}
