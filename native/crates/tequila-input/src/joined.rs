//! Xbox pads and PlayStation pads as one: which of them gives what the game reads, and whose motors turn.
//!
//! A PlayStation pad may be there twice, once as itself and once as the Xbox pad a remapping program makes of it. Its presses therefore wait
//! a moment beside a Windows pad, so that a press the program turned into another one counts once.

use std::collections::VecDeque;

use crate::feedback::Motors;
use crate::pad::{LastInput, PADS, PadState, merged, with_keys};
use crate::playstation;

/// How long a press of a PlayStation pad waits for a remapping program's press of the same finger, in microseconds: one frame at 60 a second.
const WAIT: u64 = 12_000;
/// How long after a Windows pad's press a PlayStation pad's still is the same finger's.
const OVERLAP: u64 = 16_000;

/// A virtual Xbox pad may translate A to B or to a trigger. Keep
/// recent host edges even before the first HID report. A steady pedal or
/// stick is not evidence of a remap.
#[derive(Default)]
struct HostOverlap {
    previous: Option<PadState>,
    rest: [f32; 2],
    /// When something was pressed last, and whether that was in the reading before this one, however long ago that is.
    edge: Option<u64>,
    fresh: bool,
}

impl HostOverlap {
    fn recent(&self, now: u64) -> bool {
        self.fresh || self.edge.is_some_and(|at| now.saturating_sub(at) <= OVERLAP)
    }

    fn sample(&mut self, pad: PadState, now: u64) -> bool {
        let previous = self.previous.replace(pad);
        // The first reading establishes the resting level (some pedals
        // report 1.0 at rest). Ignore jitter below the activity threshold.
        if previous.is_none() {
            self.rest = [pad.left_trigger, pad.right_trigger];
        }
        let trigger = |old: f32, new: f32| (new - old).abs() > 0.25 || (old <= 0.25 && new > 0.25);
        let pressed = pad.buttons & !previous.unwrap_or_default().buttons != 0
            || previous.is_some_and(|old| {
                trigger(old.left_trigger, pad.left_trigger) || trigger(old.right_trigger, pad.right_trigger)
            });
        self.fresh = pressed;
        if pressed {
            self.edge = Some(now);
        }
        pressed
    }

    fn held(&self, pad: PadState) -> bool {
        pad.buttons != 0
            || pad.left_trigger - self.rest[0] > 0.25
            || pad.right_trigger - self.rest[1] > 0.25
    }
}

/// Wait ([`WAIT`]) for a host translation of a new
/// button or trigger press. A rejected edge cannot reappear until release.
/// Accepted holds track the live value. Sticks never enter this filter.
#[derive(Default)]
struct HidPresses {
    down: u32,
    held: u32,
    /// The presses that wait, the oldest first, and since when.
    pending: VecDeque<(u64, u32)>,
    tap: u32,
    peaks: [f32; 2],
    output: [f32; 2],
}

impl HidPresses {
    // The two bits above the GameInput buttons track trigger edges.
    const L2: u32 = 1 << 14;
    const R2: u32 = 1 << 15;

    fn waiting(&self) -> u32 {
        self.pending.iter().fold(0, |all, (_, bits)| all | bits)
    }

    fn forget(&mut self, bits: u32) {
        for (_, waiting) in &mut self.pending {
            *waiting &= !bits;
        }
    }

    fn host_owns_trigger(&self) -> bool {
        self.down & (Self::L2 | Self::R2) & !(self.held | self.waiting()) != 0
    }

    fn sample(&mut self, pad: &mut PadState, host: bool, overlap: bool, now: u64) {
        let down = pad.buttons
            | if pad.left_trigger > 0.0 { Self::L2 } else { 0 }
            | if pad.right_trigger > 0.0 { Self::R2 } else { 0 };
        let previous = std::mem::replace(&mut self.down, down);
        let rising = down & !previous;
        // Slow squeezes can spend several readings below the activity threshold
        // before a remapper fires. Start the same wait at the first
        // active sample. Never revive a press already claimed by the host.
        let mut activated = 0;
        if host {
            for (i, (bit, level)) in [(Self::L2, pad.left_trigger), (Self::R2, pad.right_trigger)].into_iter().enumerate() {
                if level > 0.25 && self.peaks[i] <= 0.25 {
                    activated |= bit;
                }
            }
            activated &= previous & (self.held | self.waiting());
            self.held &= !activated;
            self.forget(activated);
        }
        if overlap {
            self.pending.clear();
        }
        let mut ready = 0;
        while let Some(&(at, bits)) = self.pending.front()
            // A button's second press needs a reading of its own.
            && ready & bits == 0
            && now.saturating_sub(at) >= WAIT
        {
            ready |= bits;
            self.pending.pop_front();
        }
        let waiting = self.waiting();
        if !overlap && rising | activated != 0 {
            self.pending.push_back((now, rising | activated));
        }
        self.held = (self.held | (ready & previous)) & down;
        if !host {
            // Flush on disconnect, except where a second press needs
            // an intervening up reading after a released tap.
            let flush = !(self.tap | (ready & rising));
            self.held |= down & flush;
            ready |= waiting & flush;
            self.forget(flush);
        }
        self.tap = ready & !self.held;
        pad.buttons = (self.held | self.tap) & !(Self::L2 | Self::R2);
        let triggers = [(Self::L2, &mut pad.left_trigger), (Self::R2, &mut pad.right_trigger)];
        for (i, (bit, level)) in triggers.into_iter().enumerate() {
            let last = self.peaks[i];
            self.peaks[i] = if rising & bit != 0 { *level } else { last.max(*level) };
            // Publish the pending peak once even if a fast release is
            // still partway down. Subsequent held samples stay live.
            if ready & self.held & bit != 0 {
                *level = self.peaks[i];
            } else if self.held & bit == 0 {
                *level = if self.tap & bit != 0 {
                    last
                } else if previous & down & self.waiting() & bit != 0 {
                    // Do not insert a false release while checking a slow squeeze.
                    self.output[i]
                } else {
                    0.0
                };
            }
            self.output[i] = if self.tap & bit == 0 { *level } else { 0.0 };
        }
    }
}

/// The PlayStation pad beside the Windows pads.
#[derive(Default)]
pub(crate) struct AutoHid {
    id: Option<u64>,
    presses: HidPresses,
    slots: [HostOverlap; PADS],
    /// Last active host for rumble, or None for the reporting HID pad.
    host: Option<usize>,
    /// The Windows pads that are the PlayStation pad itself, as a remapper shows it.
    pub(crate) twins: larp_triggers::twin::Twins<PADS>,
    /// Haptics stream to a DualSense now.
    pub(crate) streams: bool,
    /// The PlayStation pad whose report is used: its connection id, and its state as the pad sent it, before `route`
    /// holds any of its presses back in Auto mode. More than one may be open: a remapping program's virtual pad
    /// beside the real one, or a virtual pad left behind by an earlier connection. The oldest is not always the one
    /// in use.
    chosen: Option<(u64, PadState)>,
}

impl AutoHid {
    /// What the PlayStation pads read (`reports`, by pad) beside the Windows pads `pads` at `now` (microseconds).
    /// The report of the pad to use is put first ([`Self::pick`]).
    pub(crate) fn sample(
        &mut self,
        mode: playstation::Mode,
        pads: &[Option<PadState>; PADS],
        now: u64,
        reports: &mut Vec<(u64, PadState)>,
        read: impl FnOnce(&mut Vec<(u64, PadState)>),
    ) {
        reports.clear();
        if mode != playstation::Mode::Off {
            read(reports);
        }
        self.pick(reports);
        if mode == playstation::Mode::Auto {
            self.route(pads, reports.first_mut(), now);
        } else {
            let chosen = self.chosen;
            *self = Self { chosen, ..Self::default() };
        }
    }

    /// What the chosen pad reported, before Auto-mode routing held presses back: what the player did on the pad itself.
    pub(crate) fn physical(&self) -> PadState {
        self.chosen.map_or(PadState::REST, |(_, state)| state)
    }

    /// Picks the PlayStation pad to use and puts its report first; the others follow in their order.
    ///
    /// The pad in use stays the one in use, resting or moving, so a gentle push below [`PadState::pressed`] still
    /// counts and a virtual pad beside it never doubles it. A pad at rest gives way to one that is in use: the first
    /// listed of them, the real pad before the virtual one a remapping program makes of it. So a DualSense hot-plugged
    /// while a stale virtual pad is still listed is taken on its first press. Until a pad is in use, the newest
    /// connection is taken; an idle newcomer never takes over from a pad in use.
    fn pick(&mut self, reports: &mut Vec<(u64, PadState)>) {
        if reports.is_empty() {
            self.chosen = None;
            return;
        }
        let chosen = self.chosen.and_then(|(id, _)| reports.iter().position(|&(at, _)| at == id));
        let used = reports.iter().position(|&(_, state)| state.pressed());
        let index = match chosen {
            Some(at) if reports[at].1.pressed() => at,
            chosen => used.or(chosen).unwrap_or(reports.len() - 1),
        };
        self.chosen = Some(reports[index]);
        if index > 0 {
            reports[..=index].rotate_right(1);
        }
    }

    fn route(&mut self, pads: &[Option<PadState>; PADS], report: Option<&mut (u64, PadState)>, now: u64) {
        let id = report.as_ref().map(|r| r.0);
        let changed = self.id != id;
        if changed {
            self.id = id;
            self.presses = HidPresses::default();
        }
        let mut overlap = false;
        let mut pressed = None;
        let mut moved = None;
        for (index, (slot, pad)) in self.slots.iter_mut().zip(pads).enumerate() {
            let Some(pad) = *pad else {
                *slot = HostOverlap::default();
                if self.host == Some(index) {
                    self.host = None;
                }
                continue;
            };
            if pad.pressed() && !slot.previous.is_some_and(|old| old.pressed()) {
                moved = Some(index);
            }
            overlap |= slot.recent(now);
            // Discovery and recovery can miss the host edge entirely.
            // Only disqualify controls already down on that first report.
            if slot.sample(pad, now) || (changed && id.is_some() && slot.held(pad)) {
                overlap = true;
                pressed = Some(index);
            }
        }
        self.host = pressed.or(moved).or(self.host);
        let sticks = |pad: PadState| [pad.left_x, pad.left_y, pad.right_x, pad.right_y];
        self.twins.see(pads.map(|pad| pad.map(sticks)), report.as_ref().map(|(_, pad)| sticks(*pad)));
        if let Some((_, hid)) = report {
            self.presses.sample(hid, pads.iter().any(Option::is_some), overlap, now);
            if pressed.is_none()
                && !self.presses.host_owns_trigger()
                && (hid.buttons != 0 || (!overlap && hid.pressed()))
            {
                self.host = None;
            }
        }
    }
}

/// The one pad they make, with its triggers as far as the player asks for (`LARP_TRIGGER_FULL_AT`).
pub(crate) fn joined_input(mode: playstation::Mode, pads: &[Option<PadState>; PADS], hid: Option<PadState>) -> PadState {
    let pad = joined(mode, pads, hid);
    let [left_trigger, right_trigger] = larp_triggers::range::pulled([pad.left_trigger, pad.right_trigger]);
    PadState { left_trigger, right_trigger, ..pad }
}

/// The one pad `pads` and the PlayStation pad `hid` make.
fn joined(mode: playstation::Mode, pads: &[Option<PadState>; PADS], hid: Option<PadState>) -> PadState {
    let physical = merged(pads);
    match (mode, hid) {
        (_, None) => physical,
        (playstation::Mode::Auto, Some(ps)) => merged(&[Some(physical), Some(ps)]),
        (_, Some(ps)) => with_keys(physical, &ps),
    }
}

/// Whether one of the pads has something pressed.
pub(crate) fn any_pressed(pads: &[Option<PadState>; PADS]) -> bool {
    pads.iter().flatten().any(PadState::pressed)
}

/// Select both state and activity. An idle HID pad still owns input in
/// Native mode, so a virtual counterpart cannot take over the menu cursor.
/// `active`: a Windows pad has something pressed.
pub(crate) fn select_host_pads(
    mode: playstation::Mode,
    pads: &mut [Option<PadState>; PADS],
    active: bool,
    hid: Option<PadState>,
) -> Option<LastInput> {
    let native = mode == playstation::Mode::Native && hid.is_some();
    if native {
        pads.fill(None);
    }
    if hid.is_some_and(|pad| pad.pressed()) {
        return Some(LastInput::PlayStationPad);
    }
    (active && !native).then_some(LastInput::Pad)
}

/// A pad whose motors turn: a Windows pad by its place, a PlayStation pad by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MotorTarget {
    Host(usize),
    Hid(u64),
}

impl AutoHid {
    pub(crate) fn motor_targets(
        &self,
        mode: playstation::Mode,
        pads: &[Option<PadState>; PADS],
        reports: &[(u64, PadState)],
        targets: &mut Vec<MotorTarget>,
    ) {
        use playstation::Mode;
        targets.clear();
        if mode == Mode::Auto {
            // The first HID report supplies input. Do not also vibrate
            // a second HID pad, an idle host or the virtual counterpart.
            // A remapper's picture of the DualSense whose haptics play: the motors are played among them, where the
            // remapper's own motor reports would end them.
            let itself = |slot: usize| self.streams && self.twins.is(slot) && !reports.is_empty();
            if let Some(slot) = self.host.filter(|slot| !itself(*slot)) {
                targets.push(MotorTarget::Host(slot));
            } else if let Some(&(id, _)) = reports.first() {
                targets.push(MotorTarget::Hid(id));
            } else if let Some(slot) = pads.iter().position(Option::is_some) {
                targets.push(MotorTarget::Host(slot));
            }
            return;
        }
        if mode != Mode::Native || reports.is_empty() {
            targets.extend((0..PADS).map(MotorTarget::Host));
        }
        targets.extend(reports.iter().map(|&(id, _)| MotorTarget::Hid(id)));
    }
}

/// Tells the pads what their motors do, by `send`: those of `previous` that are not in `current` stop, before any other starts.
pub(crate) fn motor_updates(
    previous: &[MotorTarget],
    current: &[MotorTarget],
    wanted: Motors,
    mut send: impl FnMut(MotorTarget, Motors),
) {
    for &target in previous.iter().filter(|target| !current.contains(target)) {
        send(target, Motors::NONE);
    }
    for &target in current {
        send(target, wanted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feedback::Feedback;
    use crate::pad::{A, B, X, Y};
    use crate::playstation::Mode;

    /// The pads looked at every 8 ms.
    #[derive(Default)]
    struct Clocked {
        auto: AutoHid,
        now: u64,
    }

    impl Clocked {
        fn sample(
            &mut self,
            mode: Mode,
            pads: &[Option<PadState>; PADS],
            read: impl FnOnce(&mut Vec<(u64, PadState)>),
        ) -> Vec<(u64, PadState)> {
            self.now += 8_000;
            let mut reports = Vec::new();
            self.auto.sample(mode, pads, self.now, &mut reports, read);
            reports
        }
    }

    impl std::ops::Deref for Clocked {
        type Target = AutoHid;
        fn deref(&self) -> &AutoHid {
            &self.auto
        }
    }

    fn pad(buttons: u32) -> PadState {
        PadState { buttons, ..Default::default() }
    }

    fn poll(auto: &mut Clocked, host: Option<PadState>, hid: Option<(u64, PadState)>) -> Option<PadState> {
        let mut pads = [None; PADS];
        pads[PADS - 1] = host;
        let reports = auto.sample(Mode::Auto, &pads, |out| out.extend(hid));
        reports.first().map(|&(_, state)| state)
    }

    #[test]
    fn playstation_pads_are_left_alone_only_when_switched_off() {
        let mut auto = Clocked::default();
        let mut pads = [None; PADS];
        pads[PADS - 1] = Some(PadState::default());
        for (mode, wanted) in [(Mode::Off, false), (Mode::Auto, true), (Mode::Both, true), (Mode::Native, true)] {
            let mut read = false;
            auto.sample(mode, &pads, |_| read = true);
            assert_eq!(read, wanted, "{mode:?}");
        }
    }

    #[test]
    fn late_host_translation_cancels_a_released_tap() {
        let mut auto = Clocked::default();
        let mut seen = Vec::new();
        for (host, hid) in [(0, A), (0, 0), (B, 0), (0, 0)] {
            let routed = poll(&mut auto, Some(pad(host)), Some((1, pad(hid))));
            seen.push(host | routed.unwrap_or_default().buttons);
        }
        assert_eq!(seen, [0, 0, B, 0]);
    }

    #[test]
    fn host_press_before_the_first_report_still_counts() {
        for gap in 0..=1 {
            let mut auto = Clocked::default();
            poll(&mut auto, Some(pad(B)), None);
            for _ in 0..gap {
                poll(&mut auto, Some(pad(0)), None);
            }
            for hid in [A, 0, 0, 0] {
                let routed = poll(&mut auto, Some(pad(0)), Some((1, pad(hid))));
                assert_eq!(routed.unwrap_or_default().buttons, 0);
            }
        }
    }

    #[test]
    fn host_trigger_press_can_be_a_remap() {
        let mut auto = Clocked::default();
        for (rt, hid) in [(0.0, 0), (0.0, A), (1.0, A), (1.0, A), (0.0, A), (0.0, 0)] {
            let host = PadState { right_trigger: rt, ..pad(0) };
            let routed = poll(&mut auto, Some(host), Some((1, pad(hid))));
            assert_eq!(routed.unwrap_or_default().buttons, 0);
        }
    }

    #[test]
    fn remapped_trigger_stays_with_host_until_physical_release() {
        for skew in -2..=2 {
            let mut auto = Clocked::default();
            let mut pads = [None; PADS];
            let mut targets = Vec::new();
            for tick in 0..12 {
                let host = if (3 + skew..9).contains(&tick) { B } else { 0 };
                pads[2] = Some(pad(host));
                let rt = if (3..10).contains(&tick) { 0.8 } else { 0.0 };
                let hid = PadState { right_trigger: rt, ..pad(0) };
                let reports = auto.sample(Mode::Auto, &pads, |out| out.push((1, hid)));
                assert_eq!(reports.len(), 1);
                let input = joined_input(Mode::Auto, &pads, Some(reports[0].1));
                assert_eq!(input, pad(host), "skew {skew}, tick {tick}");
                auto.motor_targets(Mode::Auto, &pads, &reports, &mut targets);
                if host == B {
                    assert_eq!(targets, [MotorTarget::Host(2)], "skew {skew}, tick {tick}");
                }
            }
        }
    }

    #[test]
    fn held_remap_keeps_rumble_past_the_overlap_window() {
        let mut auto = Clocked::default();
        let stick = PadState { right_x: 0.7, ..pad(0) };
        let hid = PadState { right_trigger: 1.0, ..stick };
        for tick in 0..6 {
            assert_eq!(poll(&mut auto, Some(pad(B)), Some((1, hid))), Some(stick));
            assert_eq!(auto.host, Some(PADS - 1), "tick {tick}");
        }
        assert_eq!(poll(&mut auto, Some(pad(0)), Some((1, stick))), Some(stick));
        assert_eq!(auto.host, None);
    }

    #[test]
    fn gradual_squeeze_yields_to_a_remap_near_the_activity_threshold() {
        for delay in 0..=2 {
            let mut auto = Clocked::default();
            for (tick, rt) in [0.05, 0.15, 0.30, 0.60, 0.90, 1.0, 0.50, 0.0].into_iter().enumerate() {
                let host = if (2 + delay..6).contains(&tick) { B } else { 0 };
                let hid = PadState { right_trigger: rt, ..pad(0) };
                let routed = poll(&mut auto, Some(pad(host)), Some((1, hid))).unwrap();
                assert_eq!(routed.right_trigger, 0.0, "delay {delay}, tick {tick}");
                if tick >= 2 + delay {
                    assert_eq!(auto.host, Some(PADS - 1));
                }
            }
        }
    }

    #[test]
    fn accepted_trigger_keeps_a_peak_even_before_full_release() {
        for lead in 0..=5 {
            for fall in [0.0, 0.05, 0.3, 0.75] {
                let mut auto = Clocked::default();
                let host = Some(pad(0));
                let mut sample = |rt| {
                    let hid = PadState { right_trigger: rt, ..pad(0) };
                    poll(&mut auto, host, Some((1, hid))).unwrap().right_trigger
                };
                for _ in 0..lead {
                    sample(0.05);
                }
                let seen = [1.0, fall, fall, fall, 0.0].map(sample);
                assert_eq!(seen[2..], [1.0, fall, 0.0], "lead {lead}, fall {fall}");
            }
        }
    }

    #[test]
    fn rapid_trigger_taps_keep_the_release_between_distinct_peaks() {
        let mut auto = Clocked::default();
        let seen = [0.9, 0.0, 0.4, 0.35, 0.0].map(|rt| {
            let hid = PadState { right_trigger: rt, ..pad(0) };
            poll(&mut auto, Some(pad(0)), Some((1, hid))).unwrap().right_trigger
        });
        assert_eq!(seen, [0.0, 0.0, 0.9, 0.0, 0.4]);
    }

    #[test]
    fn independent_squeeze_rearms_once_and_tracks_the_live_hold() {
        let mut auto = Clocked::default();
        let seen = [0.1, 0.2, 0.2, 0.4, 0.6, 0.8, 0.1, 0.9, 0.0].map(|rt| {
            let hid = PadState { right_trigger: rt, ..pad(0) };
            poll(&mut auto, Some(pad(0)), Some((1, hid))).unwrap().right_trigger
        });
        assert_eq!(seen, [0.0, 0.0, 0.2, 0.2, 0.2, 0.8, 0.1, 0.9, 0.0]);
    }

    #[test]
    fn quick_trigger_release_replays_peak_without_carrying_it_into_the_next_tap() {
        let mut auto = Clocked::default();
        let seen = [1.0, 0.05, 0.0, 0.3, 0.0, 0.0].map(|lt| {
            let hid = PadState { left_trigger: lt, ..pad(0) };
            poll(&mut auto, Some(pad(0)), Some((1, hid))).unwrap().left_trigger
        });
        assert_eq!(seen, [0.0, 0.0, 1.0, 0.0, 0.0, 0.3]);
    }

    #[test]
    fn independent_triggers_keep_live_levels_and_short_taps() {
        let mut auto = Clocked::default();
        let wheel = Some(PadState { left_trigger: 1.0, ..pad(0) });
        for (lt, rt, expected_lt, expected_rt) in [
            (0.1, 0.6, 0.0, 0.0),
            (0.4, 0.0, 0.0, 0.0),
            (0.7, 0.2, 0.0, 0.6), // LT crossed the activity threshold last poll.
            (0.3, 0.0, 0.7, 0.0), // First accepted LT sample retains its peak.
            (0.0, 0.0, 0.0, 0.2),
        ] {
            let hid = PadState { left_trigger: lt, right_trigger: rt, ..pad(0) };
            let routed = poll(&mut auto, wheel, Some((1, hid))).unwrap();
            assert_eq!((routed.left_trigger, routed.right_trigger), (expected_lt, expected_rt));
        }
        let lone = PadState { left_trigger: 0.1, right_trigger: 0.9, ..pad(A) };
        assert_eq!(poll(&mut auto, None, Some((2, lone))), Some(lone));
    }

    #[test]
    fn already_held_host_owns_first_report_after_discovery_or_silence() {
        for recovering in [true, false] {
            let mut auto = Clocked::default();
            if recovering {
                poll(&mut auto, Some(pad(0)), Some((1, pad(0))));
            }
            for _ in 0..3 {
                poll(&mut auto, Some(pad(B)), None);
            }
            let seen = [B, B, B, 0, 0, 0].map(|host| {
                poll(&mut auto, Some(pad(host)), Some((1, pad(A)))).unwrap().buttons
            });
            assert_eq!(seen, [0; 6], "recovering {recovering}");
            poll(&mut auto, Some(pad(0)), Some((1, pad(0))));
            for buttons in [0, 0, A] {
                assert_eq!(poll(&mut auto, Some(pad(0)), Some((1, pad(A)))), Some(pad(buttons)));
            }
        }
    }

    #[test]
    fn known_host_trigger_hold_only_blocks_controls_down_at_discovery() {
        let mut auto = Clocked::default();
        let host = Some(PadState { right_trigger: 0.8, ..pad(0) });
        poll(&mut auto, Some(pad(0)), None);
        for _ in 0..3 {
            poll(&mut auto, host, None);
        }
        let seen = [A, A | X, A | X, A | X].map(|buttons| {
            poll(&mut auto, host, Some((1, pad(buttons)))).unwrap().buttons
        });
        assert_eq!(seen, [0, 0, 0, X]);
    }

    #[test]
    fn unplugging_host_between_two_taps_keeps_the_release() {
        let mut auto = Clocked::default();
        let seen = [(true, A), (true, 0), (false, A), (false, 0), (false, 0), (false, 0)]
            .map(|(connected, hid)| {
                poll(&mut auto, connected.then(|| pad(0)), Some((1, pad(hid)))).unwrap().buttons
            });
        assert_eq!(seen, [0, 0, A, 0, A, 0]);
    }

    #[test]
    fn auto_keeps_the_stronger_stick_pair() {
        let center = 1.0 / 255.0;
        let mut auto = Clocked::default();
        for (lx, buttons) in [(0.6, A), (0.2, 0)] {
            let host = PadState { left_x: lx, ..pad(0) };
            let hid = PadState { left_x: center, left_y: -center, ..pad(buttons) };
            for _ in 0..3 {
                let routed = poll(&mut auto, Some(host), Some((1, hid)));
                let input = joined_input(Mode::Auto, &[Some(host); PADS], routed);
                assert_eq!((input.left_x, input.left_y), (lx, 0.0));
            }
        }
    }

    #[test]
    fn unplugging_host_flushes_a_short_tap_once() {
        let mut auto = Clocked::default();
        let seen = [(Some(pad(0)), A), (None, 0), (None, 0), (None, 0)].map(|(host, hid)| {
            poll(&mut auto, host, Some((1, pad(hid)))).unwrap_or_default().buttons
        });
        assert_eq!(seen, [0, A, 0, 0]);
    }

    fn updates(old: &[MotorTarget], new: &[MotorTarget], wanted: Motors) -> Vec<(MotorTarget, Motors)> {
        let mut out = Vec::new();
        motor_updates(old, new, wanted, |target, command| out.push((target, command)));
        out
    }

    #[test]
    fn auto_hid_takeover_stops_host_instead_of_duplicating_rumble() {
        use MotorTarget::{Hid, Host};
        let running = Feedback::default().motors(12, 34);
        let stop = Motors::default();
        assert_eq!(updates(&[Host(2)], &[Hid(5)], running), [(Host(2), stop), (Hid(5), running)]);
        assert_eq!(updates(&[Hid(5)], &[Host(2)], running), [(Hid(5), stop), (Host(2), running)]);
        assert_eq!(updates(&[Hid(5)], &[], running), [(Hid(5), stop)]);
        assert_eq!(updates(&[Hid(7)], &[Hid(7)], running), [(Hid(7), running)]);
    }

    #[test]
    fn idle_host_allows_hid_taps_and_axes() {
        let mut auto = Clocked::default();
        let idle = Some(pad(0));
        let moved = PadState { left_x: 0.8, ..pad(A) };
        let first = poll(&mut auto, idle, Some((1, moved))).unwrap();
        assert_eq!((first.left_x, first.buttons), (0.8, 0));
        assert_eq!(poll(&mut auto, idle, Some((1, pad(0)))), idle);
        assert_eq!(poll(&mut auto, idle, Some((1, pad(0)))), Some(pad(A)));
        assert_eq!(poll(&mut auto, idle, Some((1, pad(0)))), idle);
        let wheel = Some(PadState { left_trigger: 1.0, left_x: 0.4, ..pad(0) });
        let mut auto = Clocked::default();
        for _ in 0..2 {
            assert_eq!(poll(&mut auto, wheel, Some((1, pad(A)))), idle);
        }
        assert_eq!(poll(&mut auto, wheel, Some((1, pad(A)))), Some(pad(A)));
        assert_eq!(poll(&mut auto, wheel, Some((1, pad(0)))), idle);
        assert_eq!(auto.host, None); // A steady pedal cannot take rumble back.
    }

    #[test]
    fn two_quick_presses_stay_separate_beside_a_held_host_button() {
        let mut auto = Clocked::default();
        let host = Some(pad(B));
        for _ in 0..3 {
            poll(&mut auto, host, Some((1, pad(0))));
        }
        let seen = [A, 0, A, 0, 0, 0].map(|buttons| {
            poll(&mut auto, host, Some((1, pad(buttons)))).unwrap().buttons
        });
        assert_eq!(seen, [0, 0, A, 0, A, 0]);
    }

    #[test]
    fn remapped_press_wins_even_one_poll_apart_and_never_leaks_on_release() {
        for (host, hid) in [
            ([B, B, 0, 0, 0], [A, A, A, 0, 0]),
            ([0, B, B, 0, 0], [A, A, 0, 0, 0]),
            ([B, 0, 0, 0, 0], [0, A, 0, 0, 0]),
            ([0, B, 0, 0, 0], [A, 0, 0, 0, 0]),
        ] {
            let mut auto = Clocked::default();
            for (host, hid) in host.into_iter().zip(hid) {
                let routed = poll(&mut auto, Some(pad(host)), Some((1, pad(hid))));
                assert_eq!(routed.unwrap_or_default().buttons, 0);
                if host != 0 {
                    assert_eq!(auto.host, Some(PADS - 1));
                }
            }
        }
    }

    #[test]
    fn the_same_finger_counts_once_at_every_frame_rate() {
        let read = |auto: &mut AutoHid, now, host, hid| {
            let mut pads = [None; PADS];
            pads[0] = Some(pad(host));
            let mut reports = Vec::new();
            auto.sample(Mode::Auto, &pads, now, &mut reports, |out| out.push((1, pad(hid))));
            reports[0].1.buttons
        };
        for frame in [4_167, 6_944, 16_667, 33_333, 100_000] {
            // The remapping program's B is seen a frame later than the pad's A, a frame earlier, and with it.
            for (host, hid) in [([0, B, B, 0], [A, A, 0, 0]), ([B, B, 0, 0], [0, A, A, 0]), ([B, B, 0, 0], [A, A, 0, 0])] {
                let mut auto = AutoHid::default();
                for (i, (host, hid)) in (0..).zip(host.into_iter().zip(hid)) {
                    assert_eq!(read(&mut auto, i * frame, host, hid), 0, "{frame} us, {i}");
                }
            }
            // A press that is only the pad's comes with the first frame after the wait.
            let mut auto = AutoHid::default();
            assert_eq!((0..9).find(|&i| read(&mut auto, i * frame, 0, A) == A), Some(WAIT.div_ceil(frame)), "{frame} us");
        }
    }

    #[test]
    fn unrelated_overlap_rearms_without_disconnect_or_releasing_other_buttons() {
        let mut auto = Clocked::default();
        let idle = Some(pad(0));
        assert_eq!(poll(&mut auto, Some(pad(B)), Some((1, pad(A)))), idle);
        for _ in 0..2 {
            assert_eq!(poll(&mut auto, idle, Some((1, pad(A)))), idle);
        }
        for _ in 0..2 {
            assert_eq!(poll(&mut auto, idle, Some((1, pad(A | X)))), idle);
        }
        assert_eq!(poll(&mut auto, idle, Some((1, pad(A | X)))), Some(pad(X)));
        poll(&mut auto, idle, Some((1, pad(0))));
        for _ in 0..2 {
            assert_eq!(poll(&mut auto, idle, Some((1, pad(A)))), idle);
        }
        assert_eq!(poll(&mut auto, idle, Some((1, pad(A)))), Some(pad(A)));
    }

    #[test]
    fn a_later_host_press_does_not_interrupt_an_accepted_hold() {
        let mut auto = Clocked::default();
        for host in [0, 0, 0, B, B, 0] {
            let hid = poll(&mut auto, Some(pad(host)), Some((1, pad(A))));
            if host == B {
                assert_eq!(hid, Some(pad(A)));
            }
        }
        assert_eq!(poll(&mut auto, Some(pad(0)), Some((1, pad(0)))), Some(pad(0)));
    }

    #[test]
    fn reconnect_silence_and_slot_reuse_discard_stale_buttons() {
        let mut auto = Clocked::default();
        let idle = Some(pad(0));
        poll(&mut auto, idle, Some((1, pad(A))));
        for _ in 0..3 {
            assert_eq!(poll(&mut auto, idle, Some((2, pad(0)))), idle);
        }
        poll(&mut auto, idle, Some((2, pad(A))));
        assert_eq!(poll(&mut auto, idle, None), None);
        for _ in 0..3 {
            assert_eq!(poll(&mut auto, idle, Some((2, pad(0)))), idle);
        }
        assert_eq!(poll(&mut auto, Some(pad(B)), Some((2, pad(A)))), idle);
        assert_eq!(poll(&mut auto, None, Some((2, pad(A)))), Some(pad(A)));
        assert_eq!(poll(&mut auto, idle, Some((2, pad(A)))), Some(pad(A)));
        assert_eq!(poll(&mut auto, idle, Some((2, pad(A)))), Some(pad(A)));
    }

    #[test]
    fn host_keeps_rumble_at_rest_until_independent_hid_activity() {
        let mut auto = Clocked::default();
        let mut pads = [None; PADS];
        pads[0] = Some(pad(0));
        pads[2] = Some(pad(B));
        use MotorTarget::{Hid, Host};
        let mut sample = |pads: &[_; PADS], state| {
            let reports = auto.sample(Mode::Auto, pads, |out| out.extend([(1, state), (2, pad(0))]));
            let mut targets = Vec::new();
            auto.motor_targets(Mode::Auto, pads, &reports, &mut targets);
            targets
        };
        assert_eq!(sample(&pads, pad(A)), [Host(2)]);
        pads[2] = Some(pad(0));
        assert_eq!(sample(&pads, pad(0)), [Host(2)]);
        assert_eq!(sample(&pads, pad(0)), [Host(2)]);
        assert_eq!(sample(&pads, PadState { right_x: 0.8, ..pad(0) }), [Hid(1)]);
        assert_eq!(sample(&pads, pad(0)), [Hid(1)]);
        pads[2] = Some(pad(B));
        assert_eq!(sample(&pads, pad(A)), [Host(2)]);
        pads[2] = None; // A different idle slot remains.
        assert_eq!(sample(&pads, pad(0)), [Hid(1)]);
    }

    #[test]
    fn a_worn_trigger_reaches_the_game_whole() {
        if !crate::alone(concat!(module_path!(), "::a_worn_trigger_reaches_the_game_whole"), &[("LARP_TRIGGER_FULL_AT", &"100,70")]) {
            return;
        }
        let worn = PadState { left_trigger: 0.5, right_trigger: 0.7, ..Default::default() };
        let joined = joined_input(Mode::Auto, &[None; PADS], Some(worn));
        assert_eq!((joined.left_trigger, joined.right_trigger), (0.5, 1.0), "a PlayStation pad");
        let pads = std::array::from_fn(|slot| (slot == 0).then_some(worn));
        assert_eq!(joined_input(Mode::Auto, &pads, None).right_trigger, 1.0, "an Xbox pad");
    }

    /// A DualSense that DS4Windows also shows as an Xbox pad: its motors are its haptics then, or the remapper's own
    /// motor reports would silence them.
    #[test]
    fn a_remapped_dualsense_keeps_its_own_motors_while_its_haptics_play() {
        
        let mut auto = AutoHid::default();
        for n in 0..200u32 {
            let (left_y, left_x) = (n as f32 / 10.0).sin_cos();
            let buttons = if n == 199 { A } else { 0 };
            let real = PadState { buttons, left_x, left_y, right_trigger: 0.7, ..Default::default() };
            let host = PadState { right_trigger: 1.0, ..real };
            let pads = std::array::from_fn(|slot| (slot == 0).then_some(host));
            let mut reports = Vec::new();
            auto.sample(Mode::Auto, &pads, u64::from(n) * 8_000, &mut reports, |out| out.push((5, real)));
            if n == 199 {
                // (The remapper's trigger counts: it is the further one.)
                assert_eq!(joined_input(Mode::Auto, &pads, reports.first().map(|r| r.1)).right_trigger, 1.0);
                let mut targets = Vec::new();
                auto.streams = false;
                auto.motor_targets(Mode::Auto, &pads, &reports, &mut targets);
                assert_eq!(targets, [MotorTarget::Host(0)], "no haptics: as before");
                auto.streams = true;
                auto.motor_targets(Mode::Auto, &pads, &reports, &mut targets);
                assert_eq!(targets, [MotorTarget::Hid(5)]);
                // Another pad that is played on, not the same one, keeps its motors.
                auto.twins = Default::default();
                auto.motor_targets(Mode::Auto, &pads, &reports, &mut targets);
                assert_eq!(targets, [MotorTarget::Host(0)]);
            }
        }
    }

    #[test]
    fn explicit_modes_do_not_replay_auto_buttons() {
        let mut auto = Clocked::default();
        let pads = [Some(pad(0)); PADS];
        for mode in [Mode::Native, Mode::Both, Mode::Off] {
            poll(&mut auto, Some(pad(0)), Some((1, pad(A))));
            let reports = auto.sample(mode, &pads, |out| {
                out.extend([(1, pad(X)), (2, pad(Y))]);
            });
            if matches!(mode, Mode::Native | Mode::Both) {
                assert_eq!(reports, [(1, pad(X)), (2, pad(Y))]);
            } else {
                assert!(reports.is_empty());
            }
            for _ in 0..3 {
                assert_eq!(poll(&mut auto, Some(pad(0)), Some((1, pad(0)))), Some(pad(0)));
            }
        }
    }

    #[test]
    fn native_takeover_stops_host_motors_once_and_respects_mute_on_fallback() {
        use MotorTarget::{Hid, Host};
        let auto = Clocked::default();
        let mut targets = Vec::new();
        let hosts = [Host(0), Host(1), Host(2), Host(3)];
        let pads = [Some(pad(0)); PADS];
        auto.motor_targets(Mode::Off, &pads, &[], &mut targets);
        assert_eq!(targets, hosts);
        auto.motor_targets(Mode::Native, &pads, &[(1, pad(0))], &mut targets);
        assert_eq!(targets, [Hid(1)]);
        let stop = Motors::default();
        assert_eq!(updates(&hosts, &targets, stop)[..4], hosts.map(|host| (host, stop)));
        auto.motor_targets(Mode::Native, &pads, &[], &mut targets);
        assert_eq!(targets, hosts);
        let mut expected = vec![(Hid(1), stop)];
        expected.extend(hosts.map(|host| (host, stop)));
        assert_eq!(updates(&[Hid(1)], &targets, stop), expected);
        auto.motor_targets(Mode::Both, &pads, &[(1, pad(0)), (2, pad(0))], &mut targets);
        assert_eq!(targets, [Host(0), Host(1), Host(2), Host(3), Hid(1), Hid(2)]);
    }

    #[test]
    fn native_preference_waits_for_reports_then_excludes_the_virtual_pad_even_at_rest() {
        let mut host = [None; PADS];
        host[2] = Some(PadState { buttons: B, ..Default::default() });
        let read = |mode, hid| {
            let mut pads = host;
            let active = any_pressed(&pads);
            let selected = select_host_pads(mode, &mut pads, active, hid);
            let input = joined_input(mode, &pads, hid);
            (input.buttons, selected)
        };
        let idle = Some(PadState::default());
        let pressed = Some(PadState { buttons: A, ..Default::default() });
        assert_eq!(read(Mode::Native, None), (B, Some(LastInput::Pad)));
        assert_eq!(read(Mode::Native, pressed), (A, Some(LastInput::PlayStationPad)));
        assert_eq!(read(Mode::Native, idle), (0, None));
        assert_eq!(read(Mode::Native, None), (B, Some(LastInput::Pad)));
        assert_eq!(read(Mode::Native, pressed), (A, Some(LastInput::PlayStationPad)));
        assert_eq!(read(Mode::Both, idle), (B, Some(LastInput::Pad)));
        assert_eq!(read(Mode::Both, pressed), (A | B, Some(LastInput::PlayStationPad)));
    }

    #[test]
    fn a_stale_virtual_pad_does_not_hide_the_pad_taken_into_use() {
        let mut auto = Clocked::default();
        let idle = pad(0);
        let mut read = |reports: &[(u64, PadState)]| {
            auto.sample(Mode::Auto, &[None; PADS], |out| out.extend_from_slice(reports))
        };
        // Only a virtual pad left behind by an earlier connection: it is all there is.
        assert_eq!(read(&[(7, idle)]), [(7, idle)]);
        // The player's pad connects later and is used. Both the stale pad and the remapping program's own virtual
        // pad are listed, the real one in between.
        assert_eq!(read(&[(7, idle), (8, pad(A))]), [(8, pad(A)), (7, idle)]);
        assert_eq!(read(&[(7, idle), (8, pad(A)), (9, pad(A))])[0], (8, pad(A)));
        // At rest the pad stays the one in use, and a gentle push below `pressed` reaches the game from it.
        let gentle = PadState { right_x: 0.1, ..pad(0) };
        let reports = read(&[(7, idle), (8, gentle), (9, gentle)]);
        assert_eq!(reports, [(8, gentle), (7, idle), (9, gentle)]);
        assert_eq!(auto.id, Some(8));
        let mut targets = Vec::new();
        auto.motor_targets(Mode::Auto, &[None; PADS], &reports, &mut targets);
        assert_eq!(targets, [MotorTarget::Hid(8)]);
    }

    #[test]
    fn another_pad_takes_over_only_once_it_is_used() {
        let mut auto = Clocked::default();
        let idle = pad(0);
        let mut read = |reports: &[(u64, PadState)]| {
            auto.sample(Mode::Auto, &[None; PADS], |out| out.extend_from_slice(reports))
        };
        // Nothing in use yet: the newest connection.
        assert_eq!(read(&[(1, idle), (2, idle)])[0], (2, idle));
        // The older pad is used.
        assert_eq!(read(&[(1, pad(B)), (2, idle)])[0], (1, pad(B)));
        // An idle newcomer does not take over from it, awake or asleep.
        assert_eq!(read(&[(1, pad(B)), (2, idle), (3, idle)])[0], (1, pad(B)));
        assert_eq!(read(&[(1, idle), (2, idle), (3, idle)])[0], (1, idle));
        // A pad also pressed beside the one in use does not take over from it.
        assert_eq!(read(&[(1, pad(B)), (2, idle), (3, pad(X))])[0], (1, pad(B)));
        // The pad in use lets go, and the other one is pressed: it takes over, and stays the one in use at rest.
        assert_eq!(read(&[(1, idle), (2, idle), (3, pad(X))])[0], (3, pad(X)));
        assert_eq!(read(&[(1, idle), (2, idle), (3, pad(X | A))])[0], (3, pad(X | A)));
        assert_eq!(read(&[(1, idle), (2, idle), (3, idle)])[0], (3, idle));
        // And the first pad pressed again takes over in its turn.
        assert_eq!(read(&[(1, pad(B)), (2, idle), (3, idle)])[0], (1, pad(B)));
    }

    #[test]
    fn the_chosen_pad_is_the_one_every_mode_reads() {
        let mut auto = Clocked::default();
        let pads = [None; PADS];
        // The stale pad is listed first; the pad in use is taken and put first for the routing.
        let reports = auto.sample(Mode::Auto, &pads, |out| out.extend([(4, pad(0)), (5, pad(A))]));
        assert_eq!(reports, [(5, pad(A)), (4, pad(0))]);
        assert_eq!(auto.id, Some(5));
        let mut targets = Vec::new();
        auto.motor_targets(Mode::Auto, &pads, &reports, &mut targets);
        assert_eq!(targets, [MotorTarget::Hid(5)]);
        // Modes that do not route still read the chosen pad first.
        let reports = auto.sample(Mode::Native, &pads, |out| out.extend([(4, pad(0)), (5, pad(0))]));
        assert_eq!(reports, [(5, pad(0)), (4, pad(0))]);
        // A pad pressed while the chosen one rests is taken in a mode that does not route either.
        let reports = auto.sample(Mode::Both, &pads, |out| out.extend([(4, pad(0)), (5, pad(X))]));
        assert_eq!(reports, [(5, pad(X)), (4, pad(0))]);
        // Nothing is chosen while there are no reports.
        assert!(auto.sample(Mode::Off, &pads, |out| out.extend([(5, pad(A))])).is_empty());
        assert_eq!(auto.chosen, None);
        assert_eq!(auto.physical(), PadState::REST);
    }

    #[test]
    fn the_prompts_hear_the_chosen_pad_before_routing_holds_its_presses_back() {
        let mut auto = Clocked::default();
        let idle = pad(0);
        let mut pads = [None; PADS];
        pads[0] = Some(idle);
        let reports = auto.sample(Mode::Auto, &pads, |out| out.extend([(7, idle), (8, pad(A))]));
        // The press waits beside the Windows pad's own translation, as the physical origin of the prompts it does not.
        assert_eq!(reports[0], (8, pad(0)));
        assert_eq!(auto.physical(), pad(A));
        assert_eq!(auto.id, Some(8));
    }
}
