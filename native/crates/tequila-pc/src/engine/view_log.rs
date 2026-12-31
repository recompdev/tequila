//! Where the picture is taken from, said in the log as scene steps: a report of a picture that
//! flickers or glimmers then carries the lines that bring it back with `LARP_SCENE`.
//! On unless `LARP_VIEW_LOG=0`. It only reads.

use std::sync::{Mutex, OnceLock, TryLockError};
use std::time::{Duration, Instant};

/// How often the world is looked at.
const SAMPLE: Duration = Duration::from_secs(1);
/// The least time between two lines, and the most while nothing changes.
const LEAST: Duration = Duration::from_secs(5);
const HEARTBEAT: Duration = Duration::from_secs(60);
const MOVED_M: f32 = 2.0;
const TURNED_DEG: f32 = 10.0;
const ZOOMED_DEG: f32 = 1.0;
/// More game minutes than this between two looks is a clock that jumped.
const JUMPED_MIN: u32 = 10;

/// What the script thread reads of the world.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sample {
    /// The player's feet.
    pub(crate) feet: [f32; 3],
    /// The gameplay camera: its place, and degrees as a scene's `camera` takes them.
    pub(crate) camera: [f32; 3],
    pub(crate) pitch: f32,
    pub(crate) heading: f32,
    pub(crate) clock: (u32, u32),
    /// The title's own word on the weather, where the weather hooks have none.
    pub(crate) weather: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct View {
    pub(crate) at: Sample,
    /// Degrees, up and down.
    pub(crate) fov: f32,
    /// The name hashes of the weather on screen and of the one it turns into (0: not known).
    pub(crate) weather: u32,
    pub(crate) next: u32,
}

#[derive(Default)]
struct State {
    sampled: Option<Instant>,
    said: Option<(Instant, View)>,
    minute: Option<u32>,
    jumped: bool,
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

fn turned(a: f32, b: f32) -> f32 {
    ((a - b + 180.0).rem_euclid(360.0) - 180.0).abs()
}

fn changed(a: &View, b: &View) -> bool {
    apart(a.at.feet, b.at.feet) > MOVED_M
        || apart(a.at.camera, b.at.camera) > MOVED_M
        || turned(a.at.pitch, b.at.pitch) > TURNED_DEG
        || turned(a.at.heading, b.at.heading) > TURNED_DEG
        || (a.fov - b.fov).abs() > ZOOMED_DEG
        || (a.weather, a.next) != (b.weather, b.next)
}

impl State {
    fn due(&mut self, now: Instant) -> bool {
        let due = self
            .sampled
            .is_none_or(|at| now.saturating_duration_since(at) >= SAMPLE);
        if due {
            self.sampled = Some(now);
        }
        due
    }

    /// One look at the world (`None`: not in it now). Whether it is to be said.
    fn see(&mut self, now: Instant, view: Option<&View>) -> bool {
        let Some(view) = view else {
            self.minute = None;
            return false;
        };
        let minute = view.at.clock.0 * 60 + view.at.clock.1;
        if let Some(before) = self.minute.replace(minute) {
            let by = before.abs_diff(minute);
            self.jumped |= by.min(1440 - by) > JUMPED_MIN;
        }
        let say = self.said.as_ref().is_none_or(|(at, said)| {
            let ago = now.saturating_duration_since(*at);
            ago >= HEARTBEAT || (ago >= LEAST && (self.jumped || changed(said, view)))
        });
        if say {
            self.said = Some((now, *view));
            self.jumped = false;
        }
        say
    }
}

/// The line: from `view:` on it can be pasted into a scene's file.
pub(crate) fn line(v: &View) -> String {
    let ([x, y, z], [cx, cy, cz], (h, m)) = (v.at.feet, v.at.camera, v.at.clock);
    let mut line = format!(
        "view: go repro {x:.2} {y:.2} {z:.2} - | camera {cx:.2} {cy:.2} {cz:.2} {:.1} {:.1} {:.1} | clock {h:02}:{m:02}",
        v.at.pitch, v.at.heading, v.fov
    );
    if v.weather != 0 {
        line += &format!(" | weather {:#010x}", v.weather);
        if v.next != 0 && v.next != v.weather {
            line += &format!(" # turning into {:#010x}", v.next);
        }
    }
    line
}

/// From the script thread, on every update. `read` is asked at most once a second, and gives
/// `None` while there is no player or picture to speak of (menus, loading).
pub(crate) fn tick(read: impl FnOnce() -> Option<Sample>) {
    static ON: OnceLock<bool> = OnceLock::new();
    static STATE: Mutex<Option<State>> = Mutex::new(None);
    if !*ON.get_or_init(|| super::enabled("LARP_VIEW_LOG")) {
        return;
    }
    // (Another worker thread is at it.)
    let mut state = match STATE.try_lock() {
        Ok(s) => s,
        Err(TryLockError::Poisoned(p)) => p.into_inner(),
        Err(TryLockError::WouldBlock) => return,
    };
    let state = state.get_or_insert_with(State::default);
    let now = Instant::now();
    if !state.due(now) {
        return;
    }
    let view = read().zip(super::view_angle::lens()).map(|(at, fov)| {
        let (weather, next) = super::weather::kinds();
        let weather = if weather != 0 { weather } else { at.weather };
        View {
            at,
            fov,
            weather,
            next,
        }
    });
    if state.see(now, view.as_ref())
        && let Some(view) = view
    {
        tracing::info!("{}", line(&view));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: View = View {
        at: Sample {
            feet: [-652.87, -182.82, 2.39],
            camera: [-652.5, -186.0, 4.1],
            pitch: -8.0,
            heading: 179.0,
            clock: (12, 30),
            weather: 0,
        },
        fov: 50.0,
        weather: 0x54A6_9840,
        next: 0x54A6_9840,
    };

    #[test]
    fn view_log_line_is_scene_steps() {
        let want = "view: go repro -652.87 -182.82 2.39 - | camera -652.50 -186.00 4.10 -8.0 179.0 50.0 | clock 12:30 | weather 0x54a69840";
        assert_eq!(line(&VIEW), want);
        let turning = View {
            next: 0x614A_1F91,
            ..VIEW
        };
        assert_eq!(line(&turning), format!("{want} # turning into 0x614a1f91"));
        let unknown = View {
            weather: 0,
            next: 0,
            ..VIEW
        };
        assert!(line(&unknown).ends_with("clock 12:30"));
    }

    #[test]
    fn says_changes_at_most_every_five_seconds_and_else_once_a_minute() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut state = State::default();
        assert!(state.see(at(0), Some(&VIEW)));
        let mut moved = VIEW;
        moved.at.feet[0] += 3.0;
        assert!(!state.see(at(4), Some(&moved)), "too soon");
        assert!(state.see(at(5), Some(&moved)));
        assert!(!state.see(at(64), Some(&moved)));
        assert!(state.see(at(65), Some(&moved)), "heartbeat");
        assert!(!state.see(at(200), None), "not in the world");
    }

    #[test]
    fn each_kind_of_change_counts_and_small_ones_do_not() {
        let mut near = VIEW;
        near.at.feet[0] += 1.9;
        near.at.heading = -172.0;
        near.fov += 0.9;
        assert!(
            !changed(&VIEW, &near),
            "9 degrees across the back is not a turn"
        );
        let mut others = [VIEW; 5];
        others[0].at.camera[2] += 2.1;
        others[1].at.pitch += 11.0;
        others[2].at.heading = -170.0;
        others[3].fov += 1.1;
        others[4].weather = 1;
        assert!(others.iter().all(|o| changed(&VIEW, o)));
    }

    #[test]
    fn a_clock_that_jumps_counts_and_one_that_runs_does_not() {
        let start = Instant::now();
        let mut state = State::default();
        let clock = |h, m| View {
            at: Sample {
                clock: (h, m),
                ..VIEW.at
            },
            ..VIEW
        };
        assert!(state.see(start, Some(&clock(23, 55))));
        for (s, m) in (1..=20).zip(0..) {
            let running = if m < 5 {
                clock(23, 55 + m)
            } else {
                clock(0, m - 5)
            };
            assert!(
                !state.see(start + Duration::from_secs(s), Some(&running)),
                "{s}"
            );
        }
        // Seen at once, said when the five seconds are over, also if nothing else differs then.
        assert!(state.see(start + Duration::from_secs(21), Some(&clock(9, 0))));
        assert!(!state.see(start + Duration::from_secs(22), Some(&clock(18, 0))));
        assert!(state.see(start + Duration::from_secs(26), Some(&clock(18, 1))));
    }
}
