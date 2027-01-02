//! What every journal has: the frames and what held the long ones up, where the camera is, the game's own time and weather.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use tequila_journal::{UNKNOWN, known, note, wants};

use crate::render::{frames, slow};

/// The longest frame since the last look, in nanoseconds.
static LONGEST: AtomicU64 = AtomicU64::new(0);
/// Where the camera was when the last frame ended (`f32`'s bits; not a number: nobody knows), and whether a menu or the map was open.
static CAMERA: [AtomicU32; 3] = [const { AtomicU32::new(f32::NAN.to_bits()) }; 3];
static IN_A_MENU: AtomicBool = AtomicBool::new(false);

/// Less than this of anything is not worth a record.
const LITTLE: Duration = Duration::from_micros(300);
/// How often the minute's frames are looked through.
const MINUTES: Duration = Duration::from_secs(1);

/// What the last look left for the next one.
#[derive(Default)]
pub(super) struct Before {
    /// When it was, and how many frames had been shown.
    shown: Option<(Instant, u64)>,
    /// The mean of the slowest hundredth of the last minute's frames, and when that was worked out.
    slow: Option<(Instant, u64)>,
    place: Option<(Instant, [f64; 3])>,
    weather: Option<i32>,
}

/// On the engine's thread at the end of a frame: only it may ask for the camera, and what the menus are is asked for there in many places.
pub(super) fn frame() {
    let at = crate::render::generate::tap::camera_at().unwrap_or([f32::NAN; 3]);
    CAMERA.iter().zip(at).for_each(|(to, at)| to.store(at.to_bits(), Relaxed));
    IN_A_MENU.store(tequila_input::paused(), Relaxed);
}

/// See [`super::shown`].
pub(super) fn shown(number: u64, took: Duration, usual: Option<Duration>, mut held: impl FnMut(usize) -> (Duration, Duration, u64)) {
    LONGEST.fetch_max(ns(took), Relaxed);
    let Some(usual) = usual.filter(|_| frames::world_drawn()) else { return };
    let all: [_; slow::KINDS] = std::array::from_fn(|kind| {
        let (longest, together, times) = held(kind);
        (longest, together.max(longest), times)
    });
    // (What the log has as "unexplained", worked out the same way.)
    let most = all.iter().filter(|h| h.0 >= LITTLE).map(|h| h.1).max().unwrap_or_default();
    note!(LongFrame { shown: number, took: ns(took), usual: ns(usual), unexplained: ns(took.saturating_sub(usual).saturating_sub(most)) });
    for (kind, (longest, together, times)) in all.into_iter().enumerate().filter(|(_, h)| h.0 >= LITTLE) {
        note!(HeldUp { shown: number, what: kind as u64, longest: ns(longest), together: ns(together), times });
    }
}

pub(super) fn sample(before: &mut Before) {
    let now = Instant::now();
    let counted = crate::render::figures::counted();
    let (in_a_menu, loading) = (IN_A_MENU.load(Relaxed), tequila_input::on_loading_screen());
    if before.slow.is_none_or(|(at, _)| now.saturating_duration_since(at) >= MINUTES) {
        before.slow = Some((now, slowest(frames::last_minute())));
    }
    if let Some((at, shown)) = before.shown.replace((now, counted.frames)) {
        note!(Frames {
            frames: counted.frames.saturating_sub(shown),
            time: ns(now.saturating_duration_since(at)),
            longest: LONGEST.swap(0, Relaxed),
            slow_hundredth: before.slow.map_or(UNKNOWN, |slow| slow.1),
            with_generated: known(frames::with_generated().map(u64::from)),
            frame: frames::now(),
            draws: counted.draws,
            in_the_world: u64::from(frames::world_drawn() && !in_a_menu && !loading),
        });
    }
    if wants::<tequila_journal::kinds::Place>() {
        place(&mut before.place, now, CAMERA.each_ref().map(|at| f64::from(f32::from_bits(at.load(Relaxed)))));
    }
    moment(&mut before.weather, in_a_menu, loading);
}

/// The mean of the slowest hundredth, in nanoseconds.
fn slowest(mut times: Vec<f32>) -> u64 {
    times.sort_by(|a, b| b.total_cmp(a));
    let part = &times[..times.len().div_ceil(100)];
    if part.is_empty() { UNKNOWN } else { (part.iter().map(|&ms| f64::from(ms)).sum::<f64>() / part.len() as f64 * 1e6) as u64 }
}

fn place(before: &mut Option<(Instant, [f64; 3])>, now: Instant, at: [f64; 3]) {
    if at.iter().any(|n| !n.is_finite()) {
        return;
    }
    let speed = before.replace((now, at)).map_or(f64::NAN, |(then, from)| {
        let way = from.iter().zip(at).map(|(a, b)| (b - a).powi(2)).sum::<f64>().sqrt();
        way / now.saturating_duration_since(then).as_secs_f64().max(1e-3)
    });
    note!(Place { x: at[0], y: at[1], z: at[2], speed });
}

fn moment(before: &mut Option<i32>, in_a_menu: bool, loading: bool) {
    // (Before there is a world its clock and its weather say nothing.)
    let seen = crate::engine::weather::tap::seen().filter(|_| frames::world_drawn());
    let number = |n: Option<i32>| known(n.and_then(|n| u64::try_from(n).ok()));
    note!(Moment {
        hour: number(seen.map(|s| s.0[0])),
        minute: number(seen.map(|s| s.0[1])),
        weather: number(seen.map(|s| s.1[0])),
        next_weather: number(seen.map(|s| s.1[1])),
        turned: seen.map_or(f64::NAN, |s| 100.0 * f64::from(s.2)),
        in_a_menu: in_a_menu.into(),
        loading: loading.into(),
    });
    let Some((_, [from, to], far)) = seen else { return };
    let mostly = if far >= 0.5 && to >= 0 { to } else { from };
    if *before != Some(mostly)
        && let Some(said) = crate::engine::weather::tap::said(mostly)
    {
        *before = Some(mostly);
        tequila_journal::fact("weather", &said);
    }
}

fn ns(time: Duration) -> u64 {
    time.as_nanos() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slowest_hundredth_is_the_mean_of_so_many() {
        assert_eq!(slowest(Vec::new()), UNKNOWN);
        assert_eq!(slowest(vec![20.0; 5]), 20_000_000);
        let mut times = vec![10.0; 198];
        times.extend([40.0, 60.0]);
        assert_eq!(slowest(times), 50_000_000);
    }

    #[test]
    fn nobody_knows_how_fast_a_camera_is_that_was_nowhere() {
        let (mut before, now) = (None, Instant::now());
        place(&mut before, now, [f64::NAN, 0.0, 0.0]);
        assert!(before.is_none());
        place(&mut before, now, [1.0, 2.0, 3.0]);
        assert_eq!(before, Some((now, [1.0, 2.0, 3.0])));
    }
}
