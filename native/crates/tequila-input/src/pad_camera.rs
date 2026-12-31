//! Independent camera shortcut, adapted from LMB v0.9.0 gameinput/pad_camera.rs (GPL-3.0-or-later).
//! Read physical pads before merging devices or replaying short taps.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::pad::{DOWN, LEFT_STICK, PADDLE_R1, PADS, PadState, RIGHT_STICK, X, Y};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadConnection {
    XInput,
    Sdl { id: u32, steam: bool },
    Hid(u64),
}

const SQUARE_DPAD_DOWN: u32 = X | DOWN;
const TRIANGLE_DPAD_DOWN: u32 = Y | DOWN;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bind {
    Off,
    SquareDpadDown,
    StickClicks,
    SteamGrip,
    TriangleDpadDown,
}

static BIND: AtomicU8 = AtomicU8::new(Bind::Off as u8);

impl Bind {
    const ALL: [Self; 5] = [
        Self::Off,
        Self::SquareDpadDown,
        Self::StickClicks,
        Self::SteamGrip,
        Self::TriangleDpadDown,
    ];

    fn from_choice(choice: u8) -> Option<Self> {
        Self::ALL.get(usize::from(choice)).copied()
    }

    pub fn choice(self) -> u8 {
        self as u8
    }

    /// Legacy numeric values have a different order from the menu.
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text.trim().to_ascii_lowercase().as_str() {
            "square_dpad_down" | "square+dpad_down" | "x_dpad_down" | "3" => Self::SquareDpadDown,
            "triangle_dpad_down" | "triangle+dpad_down" | "y_dpad_down" | "4" => {
                Self::TriangleDpadDown
            }
            "off" | "0" | "false" | "no" | "none" => Self::Off,
            "stick_clicks" | "1" => Self::StickClicks,
            "steam_grip" | "2" => Self::SteamGrip,
            _ => return None,
        })
    }
}

pub fn binding() -> Bind {
    Bind::from_choice(BIND.load(Ordering::Relaxed)).unwrap_or(Bind::Off)
}

pub fn set_binding(choice: u8) {
    if let Some(bind) = Bind::from_choice(choice) {
        BIND.store(bind.choice(), Ordering::Relaxed);
    }
}

#[derive(Default)]
struct Edge {
    connection: Option<PadConnection>,
    bind: Option<Bind>,
    held: bool,
    suppress: u32,
}

fn chord_mask(bind: Bind) -> u32 {
    match bind {
        Bind::SquareDpadDown => SQUARE_DPAD_DOWN,
        Bind::TriangleDpadDown => TRIANGLE_DPAD_DOWN,
        _ => 0,
    }
}

impl Edge {
    fn step(&mut self, connection: Option<PadConnection>, down: bool, in_play: bool) -> bool {
        let fire =
            connection.is_some() && self.connection == connection && !self.held && down && in_play;
        self.connection = connection;
        self.held = down;
        fire
    }

    fn step_with_mask(
        &mut self,
        bind: Bind,
        connection: Option<PadConnection>,
        pad: Option<PadState>,
        grips: u8,
        in_play: bool,
    ) -> (bool, u32) {
        let (down, blocked_by_trigger) = pad.map_or((false, false), |p| {
            (held(bind, p, grips), trigger_blocks(bind, p))
        });
        let mask = chord_mask(bind);
        if connection.is_none() || self.connection != connection || self.bind != Some(bind) || mask == 0 {
            self.suppress = 0;
        }
        self.bind = Some(bind);
        let fire = self.step(
            connection,
            down,
            in_play && !blocked_by_trigger && self.suppress == 0,
        );
        // A menu may open and close before the player releases the chord.
        // Keep tracking an existing hold, but never start one in the menu.
        if mask != 0 {
            let raw_buttons = pad.map_or(0, |p| p.buttons);
            if fire {
                self.suppress = mask;
            } else if self.suppress != 0 {
                // Re-pressing one half while the other is down must not toggle again.
                self.suppress = raw_buttons & mask;
            }
        }
        (fire, self.suppress)
    }
}

fn held(bind: Bind, pad: PadState, grips: u8) -> bool {
    match bind {
        Bind::Off => false,
        Bind::SquareDpadDown => pad.buttons & SQUARE_DPAD_DOWN == SQUARE_DPAD_DOWN,
        Bind::TriangleDpadDown => pad.buttons & TRIANGLE_DPAD_DOWN == TRIANGLE_DPAD_DOWN,
        Bind::StickClicks => pad.buttons & (LEFT_STICK | RIGHT_STICK) == (LEFT_STICK | RIGHT_STICK),
        Bind::SteamGrip => grips & 1 != 0,
    }
}

/// `PadPressure` uses `L3 + R3` while either trigger is fully held (`>= 1.0`).
/// Keep chord bindings from firing while RT/LT triggers are fully held.
fn trigger_blocks(bind: Bind, pad: PadState) -> bool {
    matches!(
        bind,
        Bind::StickClicks | Bind::SquareDpadDown | Bind::TriangleDpadDown
    ) && (pad.left_trigger >= 1.0 || pad.right_trigger >= 1.0)
}

/// Owned by the input reader. A short chord sampled between frames is delivered once
/// on the game thread. Independent pads cannot complete each other's chords.
#[derive(Default)]
pub(crate) struct Camera {
    edges: [Edge; PADS + 1],
    pending: bool,
}

impl Camera {
    pub(crate) fn poll(
        &mut self,
        bind: Bind,
        connections: &[PadConnection; PADS],
        pads: &mut [Option<PadState>; PADS],
        hid: &mut Option<(u64, PadState)>,
        in_play: bool,
    ) -> u32 {
        if !in_play || bind == Bind::Off {
            self.pending = false;
        }
        let mut consumed = 0;
        let mut sample = |edge: &mut Edge, id: PadConnection, pad: Option<&mut PadState>| {
            let grips = u8::from(
                matches!(id, PadConnection::Sdl { steam: true, .. })
                    && pad.as_ref().is_some_and(|p| p.buttons & PADDLE_R1 != 0),
            );
            let (fire, mask) = edge.step_with_mask(
                bind,
                pad.as_ref().map(|_| id),
                pad.as_deref().copied(),
                grips,
                in_play,
            );
            self.pending |= fire;
            if let Some(pad) = pad {
                pad.buttons &= !mask;
            }
            if fire {
                consumed |= mask;
            }
        };
        for (slot, pad) in pads.iter_mut().enumerate() {
            sample(&mut self.edges[slot], connections[slot], pad.as_mut());
        }
        let id = hid.as_ref().map_or(0, |(id, _)| *id);
        sample(
            &mut self.edges[PADS],
            PadConnection::Hid(id),
            hid.as_mut().map(|(_, pad)| pad),
        );
        consumed
    }

    pub(crate) fn take(&mut self) -> bool {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pad::{A, MENU, VIEW};

    fn from_text(text: &str) -> Bind {
        Bind::parse(text).unwrap_or(Bind::Off)
    }

    #[test]
    fn view_and_pause_go_through_immediately_and_only_the_separate_bind_toggles() {
        let mut edge = Edge::default();
        let id = Some(PadConnection::XInput);
        assert!(!edge.step(id, false, true));
        let tap = PadState {
            buttons: VIEW | MENU,
            ..PadState::default()
        };
        assert!(!edge.step(id, held(Bind::StickClicks, tap, 0), true));
        assert_eq!(tap.buttons, VIEW | MENU);
        let both = PadState {
            buttons: LEFT_STICK | RIGHT_STICK,
            ..PadState::default()
        };
        let down = held(Bind::StickClicks, both, 0);
        assert!(!edge.step(id, down, false));
        assert!(!edge.step(id, down, true));
        assert!(!edge.step(id, false, true));
        assert!(edge.step(id, down, true));
        assert!(!edge.step(id, down, true));
        assert!(held(Bind::SteamGrip, PadState::default(), 1));
        assert!(!held(Bind::SteamGrip, PadState::default(), 2));
    }

    #[test]
    fn the_camera_bind_follows_the_menu_without_a_restart() {
        for (choice, bind) in [
            (4, Bind::TriangleDpadDown),
            (3, Bind::SteamGrip),
            (2, Bind::StickClicks),
            (1, Bind::SquareDpadDown),
            (0, Bind::Off),
        ] {
            set_binding(choice);
            assert_eq!(binding(), bind);
        }
        set_binding(9);
        assert_eq!(binding(), Bind::Off);
        for square_bind in ["square_dpad_down", "square+dpad_down", "x_dpad_down", "3"] {
            assert_eq!(
                from_text(square_bind),
                Bind::SquareDpadDown,
                "{square_bind:?}"
            );
        }
        for triangle_bind in ["triangle_dpad_down", "triangle+dpad_down", "y_dpad_down", "4"] {
            assert_eq!(
                from_text(triangle_bind),
                Bind::TriangleDpadDown,
                "{triangle_bind:?}"
            );
        }
        assert_eq!(from_text(" Steam_Grip "), Bind::SteamGrip);
        assert_eq!(from_text("2"), Bind::SteamGrip);
        assert_eq!(from_text("stick_clicks"), Bind::StickClicks);
        assert_eq!(from_text("1"), Bind::StickClicks);
        for off in [
            "", " ", "default", "DEFAULT", "off", " OFF ", "0", "false", "no", "none", "unknown",
        ] {
            assert_eq!(from_text(off), Bind::Off, "{off}");
        }
    }

    #[test]
    fn square_dpad_down_toggles_once_suppresses_chord_and_leaves_focus_untouched() {
        let mut edge = Edge::default();
        let id = Some(PadConnection::XInput);
        // Connect idle.
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(PadState::default()), 0, true),
            (false, 0)
        );
        // Focus mode (L3 + R3) never fires or gets masked under SquareDpadDown.
        let focus = PadState {
            buttons: LEFT_STICK | RIGHT_STICK,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(focus), 0, true),
            (false, 0)
        );
        // Single button presses pass through unmasked.
        let just_x = PadState {
            buttons: X,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(just_x), 0, true),
            (false, 0)
        );
        let just_down = PadState {
            buttons: DOWN,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(just_down), 0, true),
            (false, 0)
        );
        // Pressing X/Square + D-Pad Down fires once and masks both bits while keeping unrelated buttons.
        let chord = PadState {
            buttons: X | DOWN | A,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(chord), 0, true),
            (true, X | DOWN)
        );
        // Held chord does not re-fire and stays masked.
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(chord), 0, true),
            (false, X | DOWN)
        );
        // Asymmetric release: X released while DOWN still held keeps DOWN masked (no character-wheel leak).
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(just_down), 0, true),
            (false, DOWN)
        );
        // Full release clears suppression so subsequent presses pass through cleanly.
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(PadState::default()), 0, true),
            (false, 0)
        );
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(just_down), 0, true),
            (false, 0)
        );
    }

    #[test]
    fn a_consumed_chord_stays_consumed_through_pause_until_full_release() {
        let mut edge = Edge::default();
        let mut step = |buttons, playing| {
            edge.step_with_mask(
                Bind::SquareDpadDown,
                Some(PadConnection::XInput),
                Some(PadState { buttons, ..PadState::REST }),
                0,
                playing,
            )
        };
        assert_eq!(step(0, true), (false, 0));
        assert_eq!(step(X | DOWN, true), (true, X | DOWN));
        assert_eq!(step(DOWN, false), (false, DOWN));
        assert_eq!(step(X | DOWN, true), (false, X | DOWN));
        assert_eq!(step(X, true), (false, X));
        assert_eq!(step(0, false), (false, 0));
        assert_eq!(step(X | DOWN, false), (false, 0));
        assert_eq!(step(X | DOWN, true), (false, 0));
        assert_eq!(step(0, true), (false, 0));
        assert_eq!(step(X | DOWN, true), (true, X | DOWN));
    }

    #[test]
    fn square_dpad_down_does_not_fire_while_trigger_is_fully_held() {
        let mut edge = Edge::default();
        let id = Some(PadConnection::XInput);
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(PadState::default()), 0, true),
            (false, 0)
        );

        let lt_chord = PadState {
            buttons: X | DOWN,
            left_trigger: 1.0,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(lt_chord), 0, true),
            (false, 0)
        );
        // Releasing LT while still holding X+DOWN must not fire either.
        let chord_only = PadState {
            buttons: X | DOWN,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(chord_only), 0, true),
            (false, 0)
        );
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(PadState::default()), 0, true),
            (false, 0)
        );

        let rt_chord = PadState {
            buttons: X | DOWN,
            right_trigger: 1.0,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(rt_chord), 0, true),
            (false, 0)
        );
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(PadState::default()), 0, true),
            (false, 0)
        );

        // Partial trigger (< 1.0) still toggles cleanly.
        let partial_lt = PadState {
            buttons: X | DOWN,
            left_trigger: 0.5,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::SquareDpadDown, id, Some(partial_lt), 0, true),
            (true, X | DOWN)
        );
    }

    #[test]
    fn triangle_dpad_down_toggles_once_suppresses_chord_and_respects_triggers() {
        let mut edge = Edge::default();
        let id = Some(PadConnection::XInput);
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(PadState::default()), 0, true),
            (false, 0)
        );
        // X + DOWN does not fire when bound to Triangle/Y + D-Pad Down.
        let square_chord = PadState {
            buttons: X | DOWN,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(square_chord), 0, true),
            (false, 0)
        );
        // Single button presses pass through unmasked.
        let just_y = PadState {
            buttons: Y,
            ..PadState::default()
        };
        let just_down = PadState {
            buttons: DOWN,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(just_y), 0, true),
            (false, 0)
        );
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(just_down), 0, true),
            (false, 0)
        );
        // Pressing Y/Triangle + D-Pad Down fires once and masks both bits while keeping unrelated buttons.
        let chord = PadState {
            buttons: Y | DOWN | A,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(chord), 0, true),
            (true, Y | DOWN)
        );
        // Held chord stays suppressed without re-firing, including asymmetric release and pause.
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(chord), 0, true),
            (false, Y | DOWN)
        );
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(just_down), 0, false),
            (false, DOWN)
        );
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(PadState::default()), 0, true),
            (false, 0)
        );
        // Full trigger blocks firing; partial trigger (< 1.0) still fires.
        let lt_chord = PadState {
            buttons: Y | DOWN,
            left_trigger: 1.0,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(lt_chord), 0, true),
            (false, 0)
        );
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(PadState::default()), 0, true),
            (false, 0)
        );
        let partial_rt = PadState {
            buttons: Y | DOWN,
            right_trigger: 0.5,
            ..PadState::default()
        };
        assert_eq!(
            edge.step_with_mask(Bind::TriangleDpadDown, id, Some(partial_rt), 0, true),
            (true, Y | DOWN)
        );
    }

    #[test]
    fn stick_clicks_does_not_fire_while_trigger_is_fully_held() {
        let mut edge = Edge::default();
        let id = Some(PadConnection::XInput);
        let step = |edge: &mut Edge, bind: Bind, pad: PadState, grips: u8| {
            edge.step(id, held(bind, pad, grips), !trigger_blocks(bind, pad))
        };
        assert!(!step(&mut edge, Bind::StickClicks, PadState::default(), 0));

        // Left trigger fully held (PadPressure chord): must not fire, even if trigger releases first.
        let lt_chord = PadState {
            buttons: LEFT_STICK | RIGHT_STICK,
            left_trigger: 1.0,
            ..PadState::default()
        };
        assert!(!step(&mut edge, Bind::StickClicks, lt_chord, 0));
        let sticks_only = PadState {
            buttons: LEFT_STICK | RIGHT_STICK,
            ..PadState::default()
        };
        assert!(!step(&mut edge, Bind::StickClicks, sticks_only, 0));
        assert!(!step(&mut edge, Bind::StickClicks, PadState::default(), 0));

        // Right trigger fully held: must not fire either.
        let rt_chord = PadState {
            buttons: LEFT_STICK | RIGHT_STICK,
            right_trigger: 1.0,
            ..PadState::default()
        };
        assert!(!step(&mut edge, Bind::StickClicks, rt_chord, 0));
        assert!(!step(&mut edge, Bind::StickClicks, PadState::default(), 0));

        // Partial trigger (< 1.0) or clean stick click fires once.
        let partial_lt = PadState {
            buttons: LEFT_STICK | RIGHT_STICK,
            left_trigger: 0.5,
            ..PadState::default()
        };
        assert!(step(&mut edge, Bind::StickClicks, partial_lt, 0));
        assert!(!step(&mut edge, Bind::StickClicks, PadState::default(), 0));

        // SteamGrip is unaffected by triggers.
        let grip_with_lt = PadState {
            left_trigger: 1.0,
            ..PadState::default()
        };
        assert!(step(&mut edge, Bind::SteamGrip, grip_with_lt, 1));
    }

    #[test]
    fn separate_pads_hotplug_and_steam_identity() {
        let mut camera = Camera::default();
        let mut connections = [PadConnection::XInput; PADS];
        let mut poll = |bind, connections: &[PadConnection; PADS], a, b, in_play| {
            let mut pads = [None; PADS];
            pads[0] = Some(PadState {
                buttons: a,
                ..PadState::REST
            });
            let mut hid = Some((
                7,
                PadState {
                    buttons: b,
                    ..PadState::REST
                },
            ));
            camera.poll(bind, connections, &mut pads, &mut hid, in_play);
            (
                camera.take(),
                pads[0].unwrap().buttons,
                hid.unwrap().1.buttons,
            )
        };
        let chord = X | DOWN;
        let square = Bind::SquareDpadDown;
        assert_eq!(poll(square, &connections, X, DOWN, true), (false, X, DOWN));
        assert_eq!(
            poll(square, &connections, chord | A, chord | MENU, true),
            (true, A, MENU)
        );
        assert_eq!(poll(square, &connections, X, 0, true), (false, 0, 0));
        assert_eq!(poll(square, &connections, chord, 0, true), (false, 0, 0));
        assert_eq!(poll(square, &connections, 0, 0, true), (false, 0, 0));
        assert_eq!(poll(square, &connections, X, 0, true), (false, X, 0));
        let grip = Bind::SteamGrip;
        assert!(!poll(grip, &connections, PADDLE_R1, 0, true).0);
        connections[0] = PadConnection::Sdl {
            id: 42,
            steam: true,
        };
        assert!(!poll(grip, &connections, PADDLE_R1, 0, true).0);
        assert!(!poll(grip, &connections, 0, 0, true).0);
        assert!(poll(grip, &connections, PADDLE_R1, 0, true).0);
        assert!(!poll(grip, &connections, 0, 0, true).0);
        assert!(!poll(grip, &connections, PADDLE_R1, 0, false).0);
        assert!(!poll(grip, &connections, PADDLE_R1, 0, true).0);
    }
}
