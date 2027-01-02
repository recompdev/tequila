//! For a place on the screen the title works out the points of the world that lie under it on the near and on the far
//! plane. It multiplies the view's three matrices and inverts the product, all in single precision. With the near
//! plane a few centimetres away and the far one ten kilometres, hardly a digit of the far point is left: it lands a
//! long way aside, and elsewhere at the camera's next step. The planes through the eye and those points are the sides
//! of the view that some things are held against, and one at the edge of the picture may be left out for a frame.
//!
//! Here the same matrices are read and the sum is done in double precision. `LARP_FIX_VIEW_CORNERS=0` turns it off.

use super::edits::{Edit, How, apply};
use crate::engine::title_code::Site;
use crate::title::get;

/// The function's first instruction, the registers it saves, and its first read of the view.
const CORNER: Site = Site {
    at: 0x55C_A220,
    bytes: &[
        0x48, 0x81, 0xEC, 0x88, 0, 0, 0, 0xC5, 0x78, 0x29, 0x6C, 0x24, 0x70, 0xC5, 0x78, 0x29, 0x64, 0x24, 0x60, 0xC5,
        0x78, 0x29, 0x5C, 0x24, 0x50, 0xC5, 0x78, 0x29, 0x54, 0x24, 0x40, 0xC5, 0x78, 0x29, 0x4C, 0x24, 0x30, 0xC5,
        0x78, 0x29, 0x44, 0x24, 0x20, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x10, 0xC5, 0xF8, 0x29, 0x34, 0x24, 0xC5, 0xF8,
        0x28, 0xA9, 0x90, 0, 0, 0,
    ],
};
const ENTRY_LEN: usize = 7;

/// In the view, for points that are rows: from the world to the camera, from there to the lens, and to the screen.
const MATRICES: [usize; 3] = [0x40, 0x80, 0x200];

type Matrix = [[f64; 4]; 4];

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    a.map(|row| std::array::from_fn(|column| (0..4).map(|k| row[k] * b[k][column]).sum()))
}

/// The points of the world at `x`, `y` of the screen and depth 0 and 1. A view that cannot be turned back gives no
/// numbers, as the title's own sum does; who asks looks for that.
fn points(view: [[[f32; 4]; 4]; 3], x: f32, y: f32) -> [[f32; 4]; 2] {
    let [camera, lens, screen] = view.map(|m| m.map(|row| row.map(f64::from)));
    let all = product(&product(&camera, &lens), &screen);
    // `point * all` is to be each of the two: four equations whose coefficients are the columns of `all`.
    let (x, y) = (f64::from(x), f64::from(y));
    let wanted = [[x, x], [y, y], [0.0, 1.0], [1.0, 1.0]];
    let mut rows: [[f64; 6]; 4] =
        std::array::from_fn(|k| std::array::from_fn(|i| if i < 4 { all[i][k] } else { wanted[k][i - 4] }));
    for k in 0..4 {
        let largest = (k..4).max_by(|&a, &b| rows[a][k].abs().total_cmp(&rows[b][k].abs())).unwrap_or(k);
        rows.swap(k, largest);
        let pivot = rows[k];
        for (at, row) in rows.iter_mut().enumerate() {
            if at != k {
                let by = row[k] / pivot[k];
                for (value, of) in row.iter_mut().zip(pivot) {
                    *value -= by * of;
                }
            }
        }
    }
    [4, 5].map(|column| {
        let [x, y, z, w] = std::array::from_fn(|k| rows[k][column] / rows[k][k]);
        [(x / w) as f32, (y / w) as f32, (z / w) as f32, 1.0]
    })
}

/// # Safety
/// The title's own call: a view, and a place for each point.
unsafe extern "system" fn corner(view: usize, x: f32, y: f32, near: *mut [f32; 4], far: *mut [f32; 4]) {
    // SAFETY: by contract; the title's function reads the three matrices from the same places.
    unsafe {
        let [at_near, at_far] = points(MATRICES.map(|at| get(view + at)), x, y);
        near.write(at_near);
        far.write(at_far);
    }
}

pub(super) fn sites() -> Vec<&'static Site> {
    vec![&CORNER]
}

/// # Safety
/// As [`super::install`].
pub(super) unsafe fn place(base: usize) -> Result<(), String> {
    let how = How::Function(ENTRY_LEN, corner as *const () as usize);
    // SAFETY: by contract; `corner` has the function's signature and does all it does.
    unsafe { apply(base, &[Edit { site: &CORNER, how }]) }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub const SCREEN: [f64; 2] = [3840.0, 2160.0];
    const FAR: f64 = 10_000.0;
    pub type Corner = unsafe extern "system" fn(usize, f32, f32, *mut [f32; 4], *mut [f32; 4]);

    /// The view's memory as the title lays it out.
    #[repr(C, align(32))]
    pub struct View(pub [u8; 0x280]);

    impl View {
        pub fn of(view: &[Matrix; 3]) -> Box<Self> {
            let mut of = Box::new(Self([0; 0x280]));
            for (matrix, at) in view.iter().zip(MATRICES) {
                let bytes: Vec<u8> = matrix.iter().flatten().flat_map(|&v| (v as f32).to_le_bytes()).collect();
                of.0[at..at + 64].copy_from_slice(&bytes);
            }
            of
        }

        /// Both points, by `corner`.
        pub fn ask(&self, corner: Corner, [x, y]: [f64; 2]) -> [[f32; 4]; 2] {
            #[repr(C, align(16))]
            struct Out([[f32; 4]; 2]);
            let mut out = Out([[f32::NAN; 4]; 2]);
            let [near, far] = &mut out.0;
            // SAFETY: a view, and room for both points, aligned as the title's.
            unsafe { corner(self.0.as_ptr() as usize, x as f32, y as f32, near, far) };
            out.0
        }
    }

    /// A camera at `eye` that looks `yaw` round and `pitch` up.
    pub fn view(eye: [f64; 3], yaw: f64, pitch: f64, near: f64) -> [Matrix; 3] {
        let ((sy, cy), (sp, cp)) = (yaw.sin_cos(), pitch.sin_cos());
        let [right, up, back] = [[cy, sy, 0.0], [sy * sp, -cy * sp, cp], [sy * cp, -cy * cp, -sp]];
        let along = |axis: [f64; 3]| -(0..3).map(|k| axis[k] * eye[k]).sum::<f64>();
        let mut camera = [[0.0; 4]; 4];
        for k in 0..3 {
            camera[k] = [right[k], up[k], back[k], 0.0];
        }
        camera[3] = [along(right), along(up), along(back), 1.0];
        let depth = FAR / (near - FAR);
        let aspect = SCREEN[0] / SCREEN[1];
        let lens =
            [[1.3, 0.0, 0.0, 0.0], [0.0, 1.3 * aspect, 0.0, 0.0], [0.0, 0.0, depth, -1.0], [0.0, 0.0, near * depth, 0.0]];
        let [w, h] = SCREEN.map(|side| side / 2.0);
        [camera, lens, [[w, 0.0, 0.0, 0.0], [0.0, -h, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [w, h, 0.0, 1.0]]]
    }

    /// Where on the screen a point of the world is.
    pub fn seen(view: &[Matrix; 3], point: [f32; 4]) -> [f64; 2] {
        let all = product(&product(&view[0], &view[1]), &view[2]);
        let at: [f64; 4] = std::array::from_fn(|k| (0..4).map(|row| f64::from(point[row]) * all[row][k]).sum());
        [at[0] / at[3], at[1] / at[3]]
    }

    pub fn corners() -> [[f64; 2]; 4] {
        [[0.0, 0.0], [SCREEN[0], 0.0], SCREEN, [0.0, SCREEN[1]]]
    }

    /// Cameras all over the map, with the near planes the game has.
    pub fn cameras() -> impl Iterator<Item = ([Matrix; 3], [f64; 3])> {
        [0.05, 0.15].into_iter().flat_map(|near| {
            (0..300).map(move |n| {
                let n = f64::from(n);
                let eye = [6000.0 * (n * 0.71).sin(), 6000.0 * (n * 1.31).cos(), 1.5 + (n * 7.0) % 400.0];
                (view(eye, n * 0.37, 0.5 * (n * 0.9).sin(), near), eye)
            })
        })
    }

    #[test]
    fn the_far_points_lie_under_the_corners_of_the_screen() {
        for (view, _) in cameras() {
            let stored = View::of(&view);
            for at in corners() {
                let [_, far] = stored.ask(corner, at);
                let found = seen(&view, far);
                let off = (found[0] - at[0]).hypot(found[1] - at[1]);
                assert!(off < 0.5, "{off} pixels aside: {far:?}");
                assert_eq!(far[3], 1.0);
            }
        }
    }

    #[test]
    fn the_near_points_are_as_near_as_the_near_plane() {
        for (view, eye) in cameras() {
            let stored = View::of(&view);
            for at in corners() {
                let [near, _] = stored.ask(corner, at);
                let away = (0..3).map(|k| (f64::from(near[k]) - eye[k]).powi(2)).sum::<f64>().sqrt();
                assert!(away < 0.25, "{away} m from the eye");
            }
        }
    }

    #[test]
    fn a_view_that_cannot_be_turned_back_gives_no_numbers() {
        let [near, far] = View([0; 0x280]).ask(corner, [1.0, 1.0]);
        assert!(near[..3].iter().chain(&far[..3]).all(|v| !v.is_finite()));
    }
}
