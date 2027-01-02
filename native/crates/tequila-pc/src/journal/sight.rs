//! Where the camera was in the last frames, and what it saw: a change counts for the eye only if it was in the picture and large enough.
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use tequila_journal::{note, wants};

use crate::render::generate;

/// Smaller on the screen than this, in pixels, a change is only counted.
pub(super) const SMALL: f32 = 8.0;
/// So many frames back it is known where the camera was.
pub(super) const CAMERAS: usize = 64;
/// A way of the camera in one frame that is a leap to somewhere else, in metres.
pub(super) const LEAP: f32 = 20.0;

/// The camera of a frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Camera {
    pub(super) at: [f32; 3],
    /// To the right, up and back.
    axes: [[f32; 3]; 3],
    /// Half of what it sees at a metre's distance, to the side and up.
    half: [f32; 2],
    /// Metres a second.
    pub(super) speed: f32,
}

pub(super) type Cameras = Arc<Vec<Camera>>;
/// Those of the last frames, the newest first.
static SEEN_BY: Mutex<Option<(Instant, Cameras)>> = Mutex::new(None);
/// How high the picture is.
static HEIGHT: AtomicU32 = AtomicU32::new(0);

pub(super) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn less(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

impl Camera {
    /// How high something of that radius is in the picture, in pixels.
    pub(super) fn size(&self, radius: f32, away: f32) -> f32 {
        radius * HEIGHT.load(Relaxed) as f32 / (away * self.half[1]).max(0.01)
    }

    /// Something there is in the picture, and not right at its edge.
    fn sees(&self, at: [f32; 3]) -> bool {
        let way = less(at, self.at);
        let [side, up, back] = self.axes.map(|axis| dot(way, axis));
        back < 0.0 && side.abs() < -back * self.half[0] * 0.95 && up.abs() < -back * self.half[1] * 0.95
    }

    /// Something of what is so near to that place is in the picture. (Beside a corner of it a little too much counts.)
    pub(super) fn touches(&self, at: [f32; 3], radius: f32) -> bool {
        let way = less(at, self.at);
        let [side, up, back] = self.axes.map(|axis| dot(way, axis));
        let within = |off: f32, half: f32| off.abs() + back * half < radius * half.hypot(1.0);
        back < radius && within(side, self.half[0]) && within(up, self.half[1])
    }
}

/// On the engine's thread at the end of a frame.
pub(super) fn frame() {
    if !wants::<tequila_journal::kinds::ThingChange>() && !wants::<tequila_journal::kinds::TreeChange>() && !wants::<tequila_journal::kinds::ObjectChange>() && !wants::<tequila_journal::kinds::LampShadow>() {
        return;
    }
    let Some((matrix, degrees, aspect)) = generate::tap::camera_sees() else { return };
    let now = Instant::now();
    let [right, up, back, at] = matrix.map(|[x, y, z, _]| [x, y, z]);
    let half = (degrees.to_radians() / 2.0).tan();
    let mut seen_by = SEEN_BY.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = Vec::with_capacity(CAMERAS);
    all.push(Camera { at, axes: [right, up, back], half: [half * aspect, half], speed: 0.0 });
    if let Some((then, before)) = &*seen_by {
        let way = less(at, before[0].at);
        let way = dot(way, way).sqrt();
        // (Somewhere else nothing that was seen before counts.)
        if way < LEAP {
            all[0].speed = way / now.saturating_duration_since(*then).as_secs_f32().max(1e-4);
            all.extend(before.iter().take(CAMERAS - 1));
        }
    }
    *seen_by = Some((now, Arc::new(all)));
}

/// Those of the last frames, the newest first. None: no frame is over yet.
pub(super) fn cameras() -> Option<Cameras> {
    SEEN_BY.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map(|seen| seen.1.clone())
}

/// Something there is in the picture, and was in each of the `back` frames before.
pub(super) fn saw(cameras: &[Camera], at: [f32; 3], back: usize) -> bool {
    cameras.len() > back && cameras[..=back].iter().all(|camera| camera.sees(at))
}

/// Writes down how the camera stands and looks now.
pub(super) fn tell() {
    let Some(cameras) = cameras() else { return };
    let Camera { at, axes: [_, up, back], half, .. } = cameras[0];
    let ([x, y, z], [up_x, up_y, up_z], [ahead_x, ahead_y, ahead_z]) = (at.map(f64::from), up.map(f64::from), back.map(|n| -f64::from(n)));
    note!(Eye { x, y, z, ahead_x, ahead_y, ahead_z, up_x, up_y, up_z, half_width: half[0].into(), half_height: half[1].into(), height: HEIGHT.load(Relaxed).into() });
}

pub(super) fn sample() {
    if let Some((_, height)) = crate::settings::picture() {
        HEIGHT.store(height, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_sees_what_is_before_it() {
        let camera = Camera { at: [10.0, 0.0, 0.0], axes: [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]], half: [1.0, 0.5], speed: 0.0 };
        assert_eq!([[20.0, 0.0, 0.0], [0.0, 0.0, 0.0], [20.0, 9.0, 0.0], [20.0, 11.0, 0.0], [20.0, 0.0, 4.0], [20.0, 0.0, 6.0]].map(|at| camera.sees(at)), [true, false, true, false, true, false]);
    }

    #[test]
    fn what_a_lamp_lights_can_be_seen_when_the_lamp_is_not() {
        let camera = Camera { at: [0.0; 3], axes: [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]], half: [1.0, 0.5], speed: 0.0 };
        assert_eq!([[20.0, 25.0, 0.0], [20.0, 30.0, 0.0], [-4.0, 0.0, 0.0], [-6.0, 0.0, 0.0], [20.0, 0.0, 14.0]].map(|at| camera.touches(at, 5.0)), [true, false, true, false, true]);
        assert!(!camera.sees([20.0, 25.0, 0.0]) && !camera.touches([20.0, 25.0, 0.0], 1.0));
    }

    #[test]
    fn what_was_in_every_picture_was_seen() {
        let here = Camera { at: [0.0; 3], axes: [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [-1.0, 0.0, 0.0]], half: [1.0, 0.5], speed: 0.0 };
        let elsewhere = Camera { at: [50.0, 0.0, 0.0], ..here };
        let all = [here, here, elsewhere];
        assert_eq!([0, 1, 2, 3].map(|back| saw(&all, [20.0, 0.0, 0.0], back)), [true, true, false, false]);
    }
}
