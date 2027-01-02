//! `tried_settings.ini` beside `settings.ini`: a setting that has not shown a picture yet is marked before it is set up. A mark that is still there
//! at the next start means the run ended with it, and that start goes back to what worked.
//!
//! A mark goes after [`PROVEN_PRESENTS`] presents with its feature at work. It is lifted for a while after [`IDLE_PRESENTS`] presents without it
//! (menus, loading), so that an end there is not blamed on it, and set again when the feature is back. A clean end of the game takes it away.
//!
//! [`TrialsState`] is the whole of the rules and touches no file and no environment; [`Trials`] keeps it on disk.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use larp_core::patience::Patience;

/// Presents with the feature at work after which its settings count as working.
pub(crate) const PROVEN_PRESENTS: u32 = 30;
/// Presents in a row without the feature after which its mark is lifted.
pub(crate) const IDLE_PRESENTS: u32 = 30;
/// How many proven signatures a group remembers, the last one used first.
const PROVEN_KEPT: usize = 16;

const NAME: &str = "tried_settings.ini";

/// The two parts that are tried, each by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    Upscaler,
    FrameGen,
}

impl Group {
    pub(crate) const ALL: [Group; 2] = [Group::Upscaler, Group::FrameGen];

    /// The keys of `settings.ini` that make up this group's signature, in its order.
    pub(crate) fn keys(self) -> &'static [&'static str] {
        match self {
            Group::Upscaler => &[
                "upscaler",
                "upscaler_mode",
                "dlss_preset",
                "ray_reconstruction",
                "rr_preset",
                "resolution",
            ],
            Group::FrameGen => &["frame_generation", "frame_generator"],
        }
    }

    /// The variables that say the same as those keys.
    fn variables(self) -> &'static [&'static str] {
        match self {
            Group::Upscaler => &[
                "LARP_UPSCALER",
                "LARP_UPSCALER_SCALE",
                "LARP_DLSS_PRESET",
                "LARP_RR",
                "LARP_DLSS_RR_PRESET",
                "LARP_RR_PRESET",
                "LARP_RESOLUTION",
            ],
            Group::FrameGen => &["LARP_FRAME_GENERATION", "LARP_FRAME_GENERATOR"],
        }
    }

    /// Whether a variable fixes any of this group, so that nothing of it is to be marked. `value`: what a variable says, if it is there; an empty
    /// one says nothing.
    pub(crate) fn overridden(self, value: impl Fn(&str) -> Option<String>) -> bool {
        self.variables()
            .iter()
            .any(|name| value(name).is_some_and(|v| !v.trim().is_empty()))
    }

    fn section(self) -> &'static str {
        match self {
            Group::Upscaler => "upscaler",
            Group::FrameGen => "frame_generation",
        }
    }

    fn at(self) -> usize {
        self as usize
    }
}

/// What one group is set to: `key=word` for each of its keys, in the words of `settings.ini`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Signature(String);

impl Signature {
    /// `word` is asked for every key of the group; none or empty: `default`.
    pub(crate) fn new(group: Group, word: impl Fn(&str) -> Option<String>) -> Signature {
        let pairs = group.keys().iter().map(|key| {
            // (What would not come back from the file as it went in is left out.)
            let said: String = word(key)
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control() && !",=;#".contains(*c))
                .collect();
            let said = said.trim().to_ascii_lowercase();
            format!("{key}={}", if said.is_empty() { "default" } else { &said })
        });
        Signature(pairs.collect::<Vec<_>>().join(","))
    }

    /// Every key at `default`.
    pub(crate) fn default_of(group: Group) -> Signature {
        Signature::new(group, |_| None)
    }

    /// The keys and their words, for putting them back.
    pub(crate) fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.split(',').filter_map(|pair| pair.split_once('='))
    }

    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.pairs().find(|(k, _)| *k == key).map(|(_, v)| v)
    }

    /// The feature is switched off by it, so there is nothing to try. (An upscaler at `default` may well be one of ours.)
    fn off(&self, group: Group) -> bool {
        match group {
            Group::Upscaler => self.get("upscaler") == Some("off"),
            Group::FrameGen => matches!(self.get("frame_generation"), Some("off" | "default")),
        }
    }

    fn read(group: Group, text: &str) -> Option<Signature> {
        let pairs: Vec<_> = text
            .split(',')
            .map(|pair| pair.split_once('='))
            .collect::<Option<_>>()?;
        let ours = pairs.len() == group.keys().len()
            && pairs
                .iter()
                .zip(group.keys())
                .all(|((k, _), key)| k.trim() == *key);
        ours.then(|| {
            Signature::new(group, |key| {
                pairs
                    .iter()
                    .find(|(k, _)| k.trim() == key)
                    .map(|(_, v)| (*v).to_owned())
            })
        })
    }
}

/// What to use in the place of settings that did not work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fallback {
    /// Settings that have worked.
    Proven(Signature),
    /// Every key of the group at `default`.
    Default,
    /// Even the defaults did not work: the caller turns the feature off (the engine's own upscaler, no frame generation).
    BuiltIn,
}

impl Fallback {
    fn text(&self) -> &str {
        match self {
            Fallback::Proven(signature) => &signature.0,
            Fallback::Default => "default",
            Fallback::BuiltIn => "builtin",
        }
    }

    fn read(group: Group, text: &str) -> Option<Fallback> {
        match text {
            "default" => Some(Fallback::Default),
            "builtin" => Some(Fallback::BuiltIn),
            _ => Signature::read(group, text).map(Fallback::Proven),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum State {
    #[default]
    Working,
    Trying {
        signature: Signature,
        last_working: Option<Signature>,
    },
    Failed {
        signature: Signature,
        fallback: Fallback,
    },
}

/// Who wants the feature set up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// The player's settings, for the game.
    Player,
    /// A variable fixes it ([`Group::overridden`]): it is not the file's to take back.
    Override,
    /// A menu looks how much memory it would take; nothing changes in what runs.
    Probe,
}

/// What [`TrialsState::begin_attempt`] made of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Attempt {
    /// Marked: set it up.
    Marked,
    /// It has worked before: set it up.
    Proven,
    /// Nothing to mark: set it up.
    Skipped,
    /// It did not work the last time: set up this in its place.
    Blocked(Fallback),
}

/// What a present did to a mark. All but `Unchanged` change what is to be on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tick {
    Unchanged,
    /// The settings work.
    Proven,
    /// The mark is away while the feature rests.
    Lifted,
    /// The feature is back, and so is the mark.
    Marked,
}

/// A group taken back at the start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Recovery {
    pub(crate) group: Group,
    pub(crate) failed: Signature,
    pub(crate) fallback: Fallback,
}

/// The settings of this run that are not proven yet. Not in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pending {
    signature: Signature,
    /// Presents with the feature, since the mark was set.
    active: u32,
    /// Presents in a row without it.
    idle: u32,
    /// The state without the mark: never `Trying`.
    before: State,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Trial {
    state: State,
    /// The last one used first.
    proven: Vec<Signature>,
    pending: Option<Pending>,
}

impl Trial {
    /// Takes the mark of this run away, proven or not.
    fn drop_pending(&mut self) {
        if let Some(pending) = self.pending.take() {
            self.state = pending.before;
        }
    }

    fn keep_proven(&mut self, signature: Signature) {
        self.proven.retain(|p| *p != signature);
        self.proven.insert(0, signature);
        self.proven.truncate(PROVEN_KEPT);
    }

    fn mark(&mut self, signature: Signature) {
        self.state = State::Trying {
            signature,
            last_working: self.proven.first().cloned(),
        };
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrialsState {
    groups: [Trial; 2],
}

impl TrialsState {
    pub(crate) fn state(&self, group: Group) -> &State {
        &self.groups[group.at()].state
    }

    /// Before the feature is set up with `signature`. What is `Marked` has to be on disk before that.
    pub(crate) fn begin_attempt(
        &mut self,
        group: Group,
        signature: Signature,
        origin: Origin,
    ) -> Attempt {
        let trial = &mut self.groups[group.at()];
        match origin {
            Origin::Probe => return Attempt::Skipped,
            Origin::Override => {
                trial.drop_pending();
                return Attempt::Skipped;
            }
            Origin::Player => {}
        }
        // (Set up again before it was proven: a new size, a new device.)
        if let Some(pending) = trial.pending.as_mut().filter(|p| p.signature == signature) {
            (pending.active, pending.idle) = (0, 0);
            trial.mark(signature);
            return Attempt::Marked;
        }
        trial.drop_pending();
        if signature.off(group) {
            return Attempt::Skipped;
        }
        if let State::Failed {
            signature: failed,
            fallback,
        } = &trial.state
            && *failed == signature
        {
            return Attempt::Blocked(fallback.clone());
        }
        if trial.proven.contains(&signature) {
            trial.keep_proven(signature);
            return Attempt::Proven;
        }
        trial.pending = Some(Pending {
            signature: signature.clone(),
            active: 0,
            idle: 0,
            before: trial.state.clone(),
        });
        trial.mark(signature);
        Attempt::Marked
    }

    /// Once for every present. `active`: the group's feature did its work in it.
    pub(crate) fn tick_present(&mut self, group: Group, active: bool) -> Tick {
        let trial = &mut self.groups[group.at()];
        let Some(pending) = trial.pending.as_mut() else {
            return Tick::Unchanged;
        };
        let marked = matches!(trial.state, State::Trying { .. });
        if !active {
            if !marked {
                return Tick::Unchanged;
            }
            pending.idle += 1;
            if pending.idle < IDLE_PRESENTS {
                return Tick::Unchanged;
            }
            pending.active = 0;
            trial.state = pending.before.clone();
            return Tick::Lifted;
        }
        pending.idle = 0;
        pending.active += 1;
        if pending.active >= PROVEN_PRESENTS {
            let signature = pending.signature.clone();
            trial.pending = None;
            trial.keep_proven(signature);
            trial.state = State::Working;
            return Tick::Proven;
        }
        if marked {
            return Tick::Unchanged;
        }
        let signature = pending.signature.clone();
        trial.mark(signature);
        Tick::Marked
    }

    /// The game ends as it should, begins again, or Windows shuts down: no mark stays.
    pub(crate) fn clean_exit(&mut self) {
        for trial in &mut self.groups {
            trial.drop_pending();
            if matches!(trial.state, State::Trying { .. }) {
                trial.state = State::Working;
            }
        }
    }

    /// The player chose these settings again himself: they may be tried once more.
    pub(crate) fn forget_failure(&mut self, group: Group) {
        let trial = &mut self.groups[group.at()];
        if matches!(trial.state, State::Failed { .. }) {
            trial.state = State::Working;
        }
        if let Some(pending) = &mut trial.pending {
            pending.before = State::Working;
        }
    }

    /// Once at the start, before anything is set up: every mark still there is of a run that ended with it.
    pub(crate) fn recover_on_startup(&mut self) -> Vec<Recovery> {
        let mut recovered = Vec::new();
        for group in Group::ALL {
            let trial = &mut self.groups[group.at()];
            trial.pending = None;
            let State::Trying {
                signature,
                last_working,
            } = &trial.state
            else {
                continue;
            };
            let (failed, last_working) = (signature.clone(), last_working.clone());
            let fallback = match last_working.filter(|l| *l != failed) {
                Some(last) => Fallback::Proven(last),
                None if failed == Signature::default_of(group) => Fallback::BuiltIn,
                None => Fallback::Default,
            };
            trial.proven.retain(|p| *p != failed);
            trial.state = State::Failed {
                signature: failed.clone(),
                fallback: fallback.clone(),
            };
            recovered.push(Recovery {
                group,
                failed,
                fallback,
            });
        }
        recovered
    }

    /// Never fails: what cannot be read counts as not there.
    pub(crate) fn parse(text: &str) -> TrialsState {
        let mut all = TrialsState::default();
        for group in Group::ALL {
            let mut section = "";
            let (mut state, mut signature, mut last_working, mut fallback) = ("", None, None, None);
            let trial = &mut all.groups[group.at()];
            for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
                if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                    section = name.trim();
                    continue;
                }
                if section != group.section() || line.starts_with([';', '#']) {
                    continue;
                }
                let Some((key, value)) = line.split_once('=') else {
                    continue;
                };
                let value = value.trim();
                match key.trim() {
                    "state" => state = value,
                    "signature" => signature = Signature::read(group, value),
                    "last_working" => last_working = Signature::read(group, value),
                    "fallback" => fallback = Fallback::read(group, value),
                    "proven" => {
                        if let Some(p) = Signature::read(group, value)
                            && !trial.proven.contains(&p)
                            && trial.proven.len() < PROVEN_KEPT
                        {
                            trial.proven.push(p);
                        }
                    }
                    _ => {}
                }
            }
            trial.state = match (state, signature) {
                ("trying", Some(signature)) => State::Trying {
                    signature,
                    last_working,
                },
                ("failed", Some(signature)) => {
                    let fallback = fallback.unwrap_or_else(|| {
                        if signature == Signature::default_of(group) {
                            Fallback::BuiltIn
                        } else {
                            Fallback::Default
                        }
                    });
                    State::Failed {
                        signature,
                        fallback,
                    }
                }
                _ => State::Working,
            };
        }
        all
    }

    pub(crate) fn serialize(&self) -> String {
        let mut text =
            String::from("; Settings being tried: kept by the program, and safe to delete.\n");
        for group in Group::ALL {
            let trial = &self.groups[group.at()];
            text.push_str(&format!("\n[{}]\n", group.section()));
            let mut line = |key: &str, value: &str| text.push_str(&format!("{key} = {value}\n"));
            let (state, more) = match &trial.state {
                State::Working => ("working", [None, None]),
                State::Trying {
                    signature,
                    last_working,
                } => (
                    "trying",
                    [
                        Some(("signature", signature.0.as_str())),
                        last_working
                            .as_ref()
                            .map(|l| ("last_working", l.0.as_str())),
                    ],
                ),
                State::Failed {
                    signature,
                    fallback,
                } => (
                    "failed",
                    [
                        Some(("signature", signature.0.as_str())),
                        Some(("fallback", fallback.text())),
                    ],
                ),
            };
            line("state", state);
            more.into_iter()
                .flatten()
                .for_each(|(key, value)| line(key, value));
            trial.proven.iter().for_each(|p| line("proven", &p.0));
        }
        text
    }
}

/// [`TrialsState`] and its file.
#[derive(Debug)]
pub(crate) struct Trials {
    path: PathBuf,
    state: TrialsState,
    /// What the file says, as far as we know.
    written: String,
}

impl Trials {
    /// Reads the file beside `settings`, takes back what the last run ended with, and writes that down.
    pub(crate) fn load(settings: &Path) -> (Trials, Vec<Recovery>) {
        let path = settings.with_file_name(NAME);
        let written =
            match Patience::of(Duration::from_secs(3)).with(|| larp_core::text::read(&path)) {
                Ok(text) => text,
                Err(e) => {
                    if e.kind() != io::ErrorKind::NotFound {
                        tracing::warn!("settings: {} is not read: {e}", path.display());
                    }
                    String::new()
                }
            };
        let mut state = TrialsState::parse(&written);
        let recovered = state.recover_on_startup();
        let mut trials = Trials {
            path,
            state,
            written,
        };
        if !recovered.is_empty() {
            trials.keep();
        }
        (trials, recovered)
    }

    pub(crate) fn state(&self, group: Group) -> &State {
        self.state.state(group)
    }

    /// [`TrialsState::begin_attempt`]; the mark is on disk when this returns.
    pub(crate) fn begin_attempt(
        &mut self,
        group: Group,
        signature: Signature,
        origin: Origin,
    ) -> Attempt {
        let attempt = self.state.begin_attempt(group, signature, origin);
        self.keep();
        attempt
    }

    /// For every present: writes only when a mark changes.
    pub(crate) fn tick_present(&mut self, group: Group, active: bool) -> Tick {
        let tick = self.state.tick_present(group, active);
        if tick != Tick::Unchanged {
            self.keep();
        }
        tick
    }

    pub(crate) fn clean_exit(&mut self) {
        self.state.clean_exit();
        self.keep();
    }

    pub(crate) fn forget_failure(&mut self, group: Group) {
        self.state.forget_failure(group);
        self.keep();
    }

    /// A failure to write is said, and tried again with the next change: the game goes on without this safety.
    fn keep(&mut self) {
        let text = self.state.serialize();
        if text == self.written {
            return;
        }
        match replace(&self.path, &text) {
            Ok(()) => self.written = text,
            Err(e) => tracing::warn!("settings: {} is not written: {e}", self.path.display()),
        }
    }
}

/// All of `text` is in the file afterwards, or the file is as it was.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let new = path.with_extension(format!(
        "ini.{}.{}.new",
        std::process::id(),
        NEXT.fetch_add(1, Relaxed)
    ));
    let mut file = std::fs::File::create_new(&new)?;
    let done = (|| {
        io::Write::write_all(&mut file, text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        Patience::of(Duration::from_secs(3)).with(|| std::fs::rename(&new, path))
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: Group = Group::Upscaler;
    const FG: Group = Group::FrameGen;

    fn upscaler(name: &str) -> Signature {
        Signature::new(UP, |key| (key == "upscaler").then(|| name.to_owned()))
    }

    fn frames(count: &str) -> Signature {
        Signature::new(FG, |key| {
            (key == "frame_generation").then(|| count.to_owned())
        })
    }

    fn begin(s: &mut TrialsState, signature: &Signature) -> Attempt {
        s.begin_attempt(UP, signature.clone(), Origin::Player)
    }

    fn presents(s: &mut TrialsState, active: bool, n: u32) -> Vec<Tick> {
        (0..n)
            .map(|_| s.tick_present(UP, active))
            .filter(|&t| t != Tick::Unchanged)
            .collect()
    }

    fn prove(s: &mut TrialsState, signature: &Signature) {
        assert_eq!(begin(s, signature), Attempt::Marked);
        assert_eq!(presents(s, true, PROVEN_PRESENTS), [Tick::Proven]);
    }

    /// The next start, from what is on disk.
    fn restart(s: &TrialsState) -> (TrialsState, Vec<Recovery>) {
        let mut next = TrialsState::parse(&s.serialize());
        let recovered = next.recover_on_startup();
        (next, recovered)
    }

    fn fallbacks(recovered: &[Recovery]) -> Vec<Fallback> {
        recovered.iter().map(|r| r.fallback.clone()).collect()
    }

    #[test]
    fn a_mark_goes_with_the_thirtieth_present_at_work() {
        let mut s = TrialsState::default();
        let dlss = upscaler("dlss");
        assert_eq!(begin(&mut s, &dlss), Attempt::Marked);
        assert_eq!(
            s.state(UP),
            &State::Trying {
                signature: dlss.clone(),
                last_working: None
            }
        );
        assert_eq!(presents(&mut s, true, PROVEN_PRESENTS - 1), []);
        assert!(matches!(s.state(UP), State::Trying { .. }));
        assert_eq!(s.tick_present(UP, true), Tick::Proven);
        assert_eq!(s.state(UP), &State::Working);
        assert_eq!(s.tick_present(UP, true), Tick::Unchanged);
        assert_eq!(restart(&s).1, []);
    }

    #[test]
    fn what_is_proven_is_not_marked_again_even_after_a_restart() {
        let mut s = TrialsState::default();
        let (dlss, fsr) = (upscaler("dlss"), upscaler("fsr"));
        prove(&mut s, &dlss);
        prove(&mut s, &fsr);
        let (mut s, _) = restart(&s);
        assert_eq!(begin(&mut s, &dlss), Attempt::Proven);
        assert_eq!(s.state(UP), &State::Working);
        // The one in use last is the one to go back to.
        assert_eq!(begin(&mut s, &upscaler("xess")), Attempt::Marked);
        assert_eq!(fallbacks(&restart(&s).1), [Fallback::Proven(dlss)]);
    }

    #[test]
    fn a_mark_left_over_goes_back_to_what_worked() {
        let mut s = TrialsState::default();
        let (dlss, xess) = (upscaler("dlss"), upscaler("xess"));
        prove(&mut s, &dlss);
        begin(&mut s, &xess);
        let (mut s, recovered) = restart(&s);
        assert_eq!(
            recovered,
            [Recovery {
                group: UP,
                failed: xess.clone(),
                fallback: Fallback::Proven(dlss.clone())
            }]
        );
        assert_eq!(
            s.state(UP),
            &State::Failed {
                signature: xess.clone(),
                fallback: Fallback::Proven(dlss.clone())
            }
        );
        assert_eq!(
            begin(&mut s, &xess),
            Attempt::Blocked(Fallback::Proven(dlss.clone()))
        );
        assert_eq!(begin(&mut s, &dlss), Attempt::Proven);
        // Still blocked a start later, and nothing is taken back twice.
        let (mut s, recovered) = restart(&s);
        assert_eq!(recovered, []);
        assert_eq!(
            begin(&mut s, &xess),
            Attempt::Blocked(Fallback::Proven(dlss))
        );
        s.forget_failure(UP);
        assert_eq!(begin(&mut s, &xess), Attempt::Marked);
    }

    #[test]
    fn without_anything_proven_the_default_and_then_the_built_in() {
        let mut s = TrialsState::default();
        begin(&mut s, &upscaler("xess"));
        let (mut s, recovered) = restart(&s);
        assert_eq!(fallbacks(&recovered), [Fallback::Default]);
        assert_eq!(begin(&mut s, &Signature::default_of(UP)), Attempt::Marked);
        let (mut s, recovered) = restart(&s);
        assert_eq!(fallbacks(&recovered), [Fallback::BuiltIn]);
        assert_eq!(
            begin(&mut s, &Signature::default_of(UP)),
            Attempt::Blocked(Fallback::BuiltIn)
        );
        assert_eq!(begin(&mut s, &upscaler("off")), Attempt::Skipped);
    }

    #[test]
    fn menus_lift_the_mark_and_the_feature_brings_it_back() {
        let mut s = TrialsState::default();
        let dlss = upscaler("dlss");
        begin(&mut s, &dlss);
        presents(&mut s, true, 20);
        assert_eq!(presents(&mut s, false, IDLE_PRESENTS - 1), []);
        assert_eq!(restart(&s).1.len(), 1);
        assert_eq!(s.tick_present(UP, false), Tick::Lifted);
        assert_eq!(s.state(UP), &State::Working);
        assert_eq!(restart(&s).1, []);
        assert_eq!(presents(&mut s, false, 100), []);
        assert_eq!(s.tick_present(UP, true), Tick::Marked);
        assert_eq!(restart(&s).1.len(), 1);
        // Counted anew from the new mark.
        assert_eq!(presents(&mut s, true, PROVEN_PRESENTS - 2), []);
        assert_eq!(s.tick_present(UP, true), Tick::Proven);
    }

    #[test]
    fn a_short_rest_does_not_count_in_a_row() {
        let mut s = TrialsState::default();
        begin(&mut s, &upscaler("dlss"));
        for _ in 0..PROVEN_PRESENTS - 1 {
            assert_eq!(presents(&mut s, false, IDLE_PRESENTS - 1), []);
            assert_eq!(s.tick_present(UP, true), Tick::Unchanged);
        }
        assert_eq!(s.tick_present(UP, true), Tick::Proven);
    }

    #[test]
    fn setting_up_again_or_something_else_starts_over() {
        let mut s = TrialsState::default();
        let (dlss, fsr) = (upscaler("dlss"), upscaler("fsr"));
        begin(&mut s, &dlss);
        presents(&mut s, true, 20);
        assert_eq!(begin(&mut s, &dlss), Attempt::Marked);
        assert_eq!(presents(&mut s, true, PROVEN_PRESENTS - 1), []);
        assert_eq!(begin(&mut s, &fsr), Attempt::Marked);
        assert_eq!(
            s.state(UP),
            &State::Trying {
                signature: fsr,
                last_working: None
            }
        );
        assert_eq!(presents(&mut s, true, PROVEN_PRESENTS), [Tick::Proven]);
        // What was left unproven is neither proven nor failed.
        assert_eq!(begin(&mut s, &dlss), Attempt::Marked);
    }

    #[test]
    fn a_clean_end_takes_every_mark_and_keeps_what_failed() {
        let mut s = TrialsState::default();
        begin(&mut s, &upscaler("xess"));
        let (mut s, _) = restart(&s);
        let failed = s.state(UP).clone();
        begin(&mut s, &upscaler("fsr"));
        s.begin_attempt(FG, frames("2x"), Origin::Player);
        s.clean_exit();
        assert_eq!(s.state(UP), &failed);
        assert_eq!(s.state(FG), &State::Working);
        assert_eq!(restart(&s).1, []);
        assert_eq!(presents(&mut s, true, PROVEN_PRESENTS), []);
        // Also a mark that was read and not recovered.
        let mut t = TrialsState::default();
        begin(&mut t, &upscaler("dlss"));
        let mut read = TrialsState::parse(&t.serialize());
        read.clean_exit();
        assert_eq!(read.state(UP), &State::Working);
    }

    #[test]
    fn probes_and_variables_mark_nothing() {
        let mut s = TrialsState::default();
        assert_eq!(
            s.begin_attempt(UP, upscaler("dlss"), Origin::Probe),
            Attempt::Skipped
        );
        assert_eq!(
            s.begin_attempt(UP, upscaler("dlss"), Origin::Override),
            Attempt::Skipped
        );
        assert_eq!(s, TrialsState::default());
        begin(&mut s, &upscaler("dlss"));
        s.begin_attempt(UP, upscaler("fsr"), Origin::Probe);
        assert!(
            matches!(s.state(UP), State::Trying { .. }),
            "a probe leaves a running trial"
        );
        s.begin_attempt(UP, upscaler("fsr"), Origin::Override);
        assert_eq!(s.state(UP), &State::Working);
        assert!(UP.overridden(|name| (name == "LARP_RESOLUTION").then(|| "2560x1440".into())));
        assert!(!UP.overridden(|_| Some(" ".into())));
        assert!(!FG.overridden(|name| (name == "LARP_UPSCALER").then(|| "dlss".into())));
    }

    #[test]
    fn the_groups_are_by_themselves() {
        let mut s = TrialsState::default();
        prove(&mut s, &upscaler("dlss"));
        assert_eq!(
            s.begin_attempt(FG, frames("2x"), Origin::Player),
            Attempt::Marked
        );
        assert_eq!(s.tick_present(UP, true), Tick::Unchanged);
        let (_, recovered) = restart(&s);
        assert_eq!(
            recovered,
            [Recovery {
                group: FG,
                failed: frames("2x"),
                fallback: Fallback::Default
            }]
        );
        for off in ["off", "default"] {
            assert_eq!(
                s.begin_attempt(FG, frames(off), Origin::Player),
                Attempt::Skipped
            );
            assert_eq!(s.state(FG), &State::Working);
        }
    }

    #[test]
    fn every_state_comes_back_from_the_file() {
        let mut s = TrialsState::default();
        prove(&mut s, &upscaler("dlss"));
        prove(&mut s, &upscaler("fsr"));
        begin(&mut s, &upscaler("xess"));
        s.begin_attempt(FG, frames("4x"), Origin::Player);
        for state in [s.clone(), restart(&s).0] {
            let text = state.serialize();
            let read = TrialsState::parse(&format!("\u{feff}{}", text.replace('\n', "\r\n")));
            assert_eq!(read.serialize(), text);
            for (a, b) in read.groups.iter().zip(&state.groups) {
                assert_eq!((&a.state, &a.proven), (&b.state, &b.proven));
            }
        }
    }

    #[test]
    fn a_damaged_file_counts_as_none() {
        for text in [
            "",
            "nonsense",
            "[upscaler]\nstate = trying\n",
            "[upscaler]\nstate = trying\nsignature = upscaler=dlss\n",
            "state = trying",
        ] {
            assert_eq!(TrialsState::parse(text), TrialsState::default(), "{text:?}");
        }
    }

    #[test]
    fn signatures_are_made_of_clean_words() {
        let s = Signature::new(UP, |key| match key {
            "upscaler_mode" => Some(" Ultra Quality ".into()),
            "upscaler" => Some("d,l=s;s#\n".into()),
            _ => None,
        });
        assert_eq!(s.get("upscaler"), Some("dlss"));
        assert_eq!(s.get("upscaler_mode"), Some("ultra quality"));
        assert_eq!(s.get("resolution"), Some("default"));
        assert_eq!(s.pairs().count(), UP.keys().len());
        assert_eq!(Signature::read(UP, &s.0), Some(s));
    }

    #[test]
    fn the_file_stands_beside_the_settings_and_recovers() {
        let folder = std::env::temp_dir().join(format!("tried-settings-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let settings = folder.join("settings.ini");
        let (mut trials, recovered) = Trials::load(&settings);
        assert_eq!(recovered, []);
        assert_eq!(
            trials.begin_attempt(UP, upscaler("dlss"), Origin::Player),
            Attempt::Marked
        );
        assert!(
            std::fs::read_to_string(folder.join(NAME))
                .unwrap()
                .contains("state = trying")
        );
        let (mut trials, recovered) = Trials::load(&settings);
        assert_eq!(fallbacks(&recovered), [Fallback::Default]);
        trials.begin_attempt(UP, upscaler("fsr"), Origin::Player);
        trials.clean_exit();
        assert_eq!(Trials::load(&settings).1, []);
        let names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [NAME], "no temporary file stays");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
