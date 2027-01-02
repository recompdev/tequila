//! Where the camera is, for the journal.
use super::*;

/// Where it is. (On a thread of the engine's.)
pub(crate) fn camera_at() -> Option<[f32; 3]> {
    camera().map(|camera| [0, 1, 2].map(|i| camera.matrix[3][i]))
}

/// Its matrix (rows right, up, back and place), the angle from top to bottom in degrees, and width by height. (On a thread of the engine's.)
pub(crate) fn camera_sees() -> Option<([[f32; 4]; 4], f32, f32)> {
    camera().map(|camera| (camera.matrix, camera.degrees, camera.aspect))
}
