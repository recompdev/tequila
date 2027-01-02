//! The area in which the title keeps objects in full detail holds still while the camera does
//! (`LARP_STEADY_NEAR_DETAIL`).
//!
//! The title finds that area from the four far corners of its view, some 10,000 units away. A corner is a
//! point of the screen taken back through the view's three matrices: multiplied together, turned round and
//! applied, all in single precision. The far plane is so far beyond the near one that the depths of the two
//! ends differ by five millionths of the whole, which is what single precision has left after the
//! translation of the camera, thousands of units from the origin. So the corners jump by hundreds of units
//! from one picture to the next as the sub-pixel jitter alone changes, the area's sides swing with them, and
//! a small thing next to the player (a flower, a bottle) that a side sweeps over is gone for one picture.
//!
//! The eight calls that ask for these corners now come here. The title's function runs as before, for the
//! near points and for whatever it is asked of a view that cannot be turned round; then the far point is
//! worked out again from the same three matrices and the same point of the screen in double precision
//! ([`seen_through`]) and put in place of the title's. Nothing else is asked of the corners, the function's
//! other callers keep it as it is, and neither the matrices nor any distance change: where the title's figure
//! was right, this one is the same.
//!
//! The defect is in the title's own code, not in how it runs here. On by default.
//! `LARP_STEADY_NEAR_DETAIL=0` (or `off`) leaves the title's corners. Nothing is placed unless the
//! function and all eight calls are the ones this was written for. One line, after [`SAY_AFTER`] corners, says how
//! far off the title's were.
//!
//! The arithmetic, the line and the tests are from Mandy (6bbf8219, `apps/leonida/src/near_detail.rs`), the
//! places and their bytes from Bedrock (420813ba, `apps/larp/src/cull_area.rs`), which has it from PengVIn
//! 0.3.2 by joshdude (`cull_area.rs`); all GPL-3.0-or-later.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::engine::title_code::{self, Site};

/// The title's function: its beginning and how it loads two of the matrices from the view (`rcx`).
const CORNER: Site = Site {
    at: 0x55C_A220,
    bytes: &[
        0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00, 0xC5, 0x78, 0x29, 0x6C, 0x24, 0x70, 0xC5, 0x78, 0x29, 0x64, 0x24, 0x60, 0xC5,
        0x78, 0x29, 0x5C, 0x24, 0x50, 0xC5, 0x78, 0x29, 0x54, 0x24, 0x40, 0xC5, 0x78, 0x29, 0x4C, 0x24, 0x30, 0xC5, 0x78, 0x29,
        0x44, 0x24, 0x20, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x10, 0xC5, 0xF8, 0x29, 0x34, 0x24, 0xC5, 0xF8, 0x28, 0xA9, 0x90, 0x00,
        0x00, 0x00, 0xC4, 0xE2, 0x79, 0x18, 0x41, 0x44, 0xC5, 0x78, 0x28, 0x81, 0xB0, 0x00, 0x00, 0x00, 0xC4, 0x62, 0x79, 0x18,
        0x49, 0x4C, 0xC5, 0xF8, 0x28, 0xB1, 0x80, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0x79, 0x18, 0x59, 0x40, 0xC5, 0xF8, 0x28, 0xB9,
        0xA0, 0x00, 0x00, 0x00,
    ],
};
/// The calls of it that the area is made from: four for the one of five points, four for the one of eight.
const CALLS: [(usize, [u8; 5]); 8] = [
    (0xA1_C6C9, [0xE8, 0x52, 0xDB, 0xBA, 0x04]),
    (0xA1_C6E6, [0xE8, 0x35, 0xDB, 0xBA, 0x04]),
    (0xA1_C703, [0xE8, 0x18, 0xDB, 0xBA, 0x04]),
    (0xA1_C720, [0xE8, 0xFB, 0xDA, 0xBA, 0x04]),
    (0xA1_C8AB, [0xE8, 0x70, 0xD9, 0xBA, 0x04]),
    (0xA1_C8CD, [0xE8, 0x4E, 0xD9, 0xBA, 0x04]),
    (0xA1_C8EF, [0xE8, 0x2C, 0xD9, 0xBA, 0x04]),
    (0xA1_C914, [0xE8, 0x07, 0xD9, 0xBA, 0x04]),
];

/// In a view, three matrices of 16 `f32`, for points written as rows: the world as the camera sees it, the lens,
/// and the picture's place in pixels.
const CAMERA: usize = 0x40;
const LENS: usize = 0x80;
const SCREEN: usize = 0x200;

/// The corners after which the line is said: two minutes of play or so.
const SAY_AFTER: u32 = 30_000;

/// The title's function `(view, x, y, near, far)`: a point of the screen in pixels, and where it lies in the world on
/// the view's near and far planes (each with a fourth component of 1).
type Corner = unsafe extern "system" fn(*const u8, f32, f32, *mut [f32; 4], *mut [f32; 4]);

static TITLE: AtomicUsize = AtomicUsize::new(0);
static ASKED: AtomicU32 = AtomicU32::new(0);
/// The most the title's far point was off along an axis, as the bits of a number that is not negative (they compare as
/// the numbers do).
static OFF: AtomicU32 = AtomicU32::new(0);

/// Rows of four, for points written as rows.
type Matrix = [[f64; 4]; 4];

/// # Safety
/// A matrix of 16 numbers can be read at `at` of `view`.
unsafe fn matrix(view: *const u8, at: usize) -> Matrix {
    // SAFETY: this function's contract.
    unsafe { view.add(at).cast::<[[f32; 4]; 4]>().read_unaligned() }.map(|row| row.map(f64::from))
}

/// `first`, then `then`.
fn product(first: &Matrix, then: &Matrix) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..4).map(|k| first[r][k] * then[k][c]).sum()))
}

/// The determinant, by the pairs of columns of the two upper rows with those of the two lower ones.
fn determinant(m: &Matrix) -> f64 {
    let pair = |r: usize, a: usize, b: usize| m[r][a] * m[r + 1][b] - m[r][b] * m[r + 1][a];
    pair(0, 0, 1) * pair(2, 2, 3) - pair(0, 0, 2) * pair(2, 1, 3)
        + pair(0, 0, 3) * pair(2, 1, 2)
        + pair(0, 1, 2) * pair(2, 0, 3)
        - pair(0, 1, 3) * pair(2, 0, 2)
        + pair(0, 2, 3) * pair(2, 0, 1)
}

/// The point of the world that `to_screen` takes to `on_screen`, up to the scale both have. By Cramer's rule each of its
/// components is the determinant with that row replaced, over one that all four share: the fourth divides it out.
/// `None` where there is no such point.
fn seen_through(to_screen: &Matrix, on_screen: [f64; 4]) -> Option<[f32; 4]> {
    let [x, y, z, w] = std::array::from_fn(|row| {
        let mut replaced = *to_screen;
        replaced[row] = on_screen;
        determinant(&replaced)
    });
    let point = [x / w, y / w, z / w].map(|v| v as f32);
    point
        .iter()
        .all(|v| v.is_finite())
        .then_some([point[0], point[1], point[2], 1.0])
}

/// The far point of (`x`, `y`) in `view`.
///
/// # Safety
/// `view` is one of the title's views.
unsafe fn far_point(view: *const u8, x: f32, y: f32) -> Option<[f32; 4]> {
    // SAFETY: this function's contract.
    let [camera, lens, screen] = [CAMERA, LENS, SCREEN]
        .map(|at| unsafe { matrix(view, at) });
    seen_through(
        &product(&product(&camera, &lens), &screen),
        [f64::from(x), f64::from(y), 1.0, 1.0],
    )
}

/// Counts a corner and how far off the title's was; the line's text when it is due.
fn note(asked: &AtomicU32, off: &AtomicU32, title: [f32; 4], ours: [f32; 4]) -> Option<String> {
    let apart = (0..3)
        .map(|i| (title[i] - ours[i]).abs())
        .fold(0.0, f32::max);
    if apart.is_finite() {
        off.fetch_max(apart.to_bits(), Ordering::Relaxed);
    }
    (asked.fetch_add(1, Ordering::Relaxed) + 1 == SAY_AFTER).then(|| {
        format!(
            "near detail: over {SAY_AFTER} far corners of the view the title's were up to {:.0} units off (LARP_STEADY_NEAR_DETAIL)",
            f32::from_bits(off.load(Ordering::Relaxed))
        )
    })
}

/// In place of the title's function in the eight calls.
unsafe extern "system" fn corner(
    view: *const u8,
    x: f32,
    y: f32,
    near: *mut [f32; 4],
    far: *mut [f32; 4],
) {
    // SAFETY: stored before the first call is changed; the title's own function and arguments.
    unsafe {
        std::mem::transmute::<usize, Corner>(TITLE.load(Ordering::Acquire))(view, x, y, near, far)
    };
    // SAFETY: the title's view, which its function has just read, and the point it has just written.
    unsafe {
        let Some(point) = far_point(view, x, y) else {
            return;
        };
        if let Some(line) = note(&ASKED, &OFF, far.read_unaligned(), point) {
            tracing::info!("{line}");
        }
        far.write_unaligned(point);
    }
}

/// Changes the eight calls, or none where any of the code is another.
///
/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet.
unsafe fn place(base: usize) -> Result<(), String> {
    let calls = CALLS.each_ref().map(|(at, bytes)| Site { at: *at, bytes });
    let sites: Vec<&Site> = std::iter::once(&CORNER).chain(&calls).collect();
    // SAFETY: by contract.
    unsafe { title_code::compare(base, &sites) }?;
    TITLE.store(base + CORNER.at, Ordering::Release);
    for (at, bytes) in &CALLS {
        // SAFETY: a direct call of the title's function, compared above; the hook has its signature. (Those before one
        // that is refused stay: each corner is good by itself.)
        unsafe { larp_loader::call_site(base + at, bytes, corner as *const () as usize) }.map_err(|e| format!("+{at:#x}: {e}"))?;
    }
    Ok(())
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        "LARP_STEADY_NEAR_DETAIL",
        "the area of full detail near the player holds still with the camera",
        "small things near the player can be gone for a picture",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base) },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: [f32; 2] = [2560.0, 1440.0];
    const CORNERS: [[f32; 2]; 4] = [[0.0, 0.0], [SIZE[0], 0.0], SIZE, [0.0, SIZE[1]]];
    const NEAR: f64 = 0.05;
    const FAR: f64 = 10_000.0;
    /// Tangents of half the angles of view, across and up.
    const HALF: [f64; 2] = [0.8, 0.45];

    /// A view as the title keeps them, in its own precision: the matrices the function reads, among bytes of ours.
    #[repr(C, align(16))]
    struct View([u8; 0x240]);

    /// The camera at `eye`, turned `turn` about the vertical, its picture moved by `jitter` pixels.
    fn view(eye: [f64; 3], turn: f64, jitter: [f64; 2]) -> View {
        let (sin, cos) = turn.sin_cos();
        // Right, up and back, z being the world's vertical.
        let axes = [[cos, sin, 0.0], [0.0, 0.0, 1.0], [sin, -cos, 0.0]];
        let mut camera = [[0.0; 4]; 4];
        for (c, axis) in axes.iter().enumerate() {
            for r in 0..3 {
                camera[r][c] = axis[r];
                camera[3][c] -= axis[r] * eye[r];
            }
        }
        camera[3][3] = 1.0;
        let size = SIZE.map(f64::from);
        let [jx, jy] = [2.0 * jitter[0] / size[0], 2.0 * jitter[1] / size[1]];
        let deep = FAR / (NEAR - FAR);
        let lens = [
            [1.0 / HALF[0], 0.0, 0.0, 0.0],
            [0.0, 1.0 / HALF[1], 0.0, 0.0],
            [jx, jy, deep, -1.0],
            [0.0, 0.0, deep * NEAR, 0.0],
        ];
        let [w, h] = size.map(|v| v / 2.0);
        let screen = [
            [w, 0.0, 0.0, 0.0],
            [0.0, -h, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [w, h, 0.0, 1.0],
        ];
        let mut bytes = [0xA5; 0x240];
        for (at, m) in [
            (CAMERA, camera),
            (LENS, lens),
            (SCREEN, screen),
        ] {
            for (i, value) in m.iter().flatten().enumerate() {
                bytes[at + 4 * i..at + 4 * i + 4].copy_from_slice(&(*value as f32).to_le_bytes());
            }
        }
        View(bytes)
    }

    fn ours(view: &View, [x, y]: [f32; 2]) -> [f32; 4] {
        // SAFETY: a view of ours with every matrix in it.
        unsafe { far_point(view.0.as_ptr(), x, y) }.expect("a view that can be turned round")
    }

    /// The jitters of a still camera, in pixels.
    const JITTERS: [[f64; 2]; 6] = [
        [0.0, 0.0],
        [0.25, -0.17],
        [-0.375, 0.28],
        [0.125, 0.39],
        [-0.44, -0.06],
        [0.31, 0.11],
    ];
    const EYE: [f64; 3] = [-3805.5, -6096.5, 12.5];

    /// How far a still camera's corners move from picture to picture, along an axis.
    fn swing(mut corner: impl FnMut(&View, [f32; 2]) -> [f32; 4]) -> f32 {
        let mut most = 0.0f32;
        for turn in [0.3, 1.9, 4.4] {
            for at in CORNERS {
                let seen: Vec<_> = JITTERS
                    .iter()
                    .map(|&jitter| corner(&view(EYE, turn, jitter), at))
                    .collect();
                for axis in 0..3 {
                    let along = || seen.iter().map(|p| p[axis]);
                    most = most
                        .max(along().fold(f32::MIN, f32::max) - along().fold(f32::MAX, f32::min));
                }
            }
        }
        most
    }

    /// What a pixel's jitter moves the far plane's corner by, truly: half a pixel's width there, twice, and the rounding
    /// of what the title keeps in single precision.
    const TRULY: f32 = 10.0;

    #[test]
    fn a_still_camera_s_far_corners_hold_still() {
        let most = swing(ours);
        assert!(most < TRULY, "{most} units");
    }

    #[test]
    fn the_far_corners_are_where_the_lens_puts_them() {
        for turn in [0.0_f64, 0.7, 2.5, -1.3] {
            let (sin, cos) = turn.sin_cos();
            let there = view(EYE, turn, [0.0, 0.0]);
            // The far plane the title's own rounded figures give, some way from the one asked for.
            // SAFETY: a view of ours.
            let lens = unsafe { matrix(there.0.as_ptr(), LENS) };
            let far = lens[3][2] / (lens[2][2] + 1.0);
            assert!((far / FAR - 1.0).abs() < 0.02, "{far}");
            for at in CORNERS {
                let side = [
                    2.0 * f64::from(at[0] / SIZE[0]) - 1.0,
                    1.0 - 2.0 * f64::from(at[1] / SIZE[1]),
                ];
                let [right, up] = [side[0] * HALF[0] * far, side[1] * HALF[1] * far];
                let expected = [
                    EYE[0] + right * cos - far * sin,
                    EYE[1] + right * sin + far * cos,
                    EYE[2] + up,
                ];
                let seen = ours(&there, at);
                for axis in 0..3 {
                    assert!(
                        (f64::from(seen[axis]) - expected[axis]).abs() < 0.1,
                        "{turn} {at:?}: {seen:?}, not {expected:?}"
                    );
                }
                assert_eq!(seen[3], 1.0);
            }
        }
    }

    #[test]
    fn a_view_that_cannot_be_turned_round_has_no_corner() {
        let mut flat = view(EYE, 0.3, [0.0, 0.0]);
        flat.0[LENS..LENS + 64].fill(0);
        // SAFETY: a view of ours.
        assert_eq!(unsafe { far_point(flat.0.as_ptr(), 0.0, 0.0) }, None);
    }

    #[test]
    fn the_line_says_the_most_the_title_was_off_once() {
        let (asked, off) = (AtomicU32::new(0), AtomicU32::new(0));
        let mut lines = Vec::new();
        for n in 0..SAY_AFTER + 5 {
            let title = match n {
                7 => [0.0, -300.0, 0.0, 1.0],
                8 => [f32::NAN, 9999.0, 0.0, 1.0],
                9 => [f32::INFINITY, 0.0, 0.0, 1.0],
                _ => [20.0, 0.0, 0.0, 1.0],
            };
            lines.extend(note(&asked, &off, title, [0.0, 0.0, 0.0, 1.0]));
        }
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("up to 9999 units"), "{}", lines[0]);
    }

    #[test]
    fn the_calls_are_those_of_the_function() {
        for (at, bytes) in &CALLS {
            let distance = i32::from_le_bytes(bytes[1..].try_into().unwrap());
            assert_eq!((bytes[0], (at + 5).wrapping_add_signed(distance as isize)), (0xE8, CORNER.at), "+{at:#x}");
        }
    }

    #[test]
    fn other_code_is_left_as_it_is() {
        let calls = CALLS.each_ref().map(|(at, bytes)| Site { at: *at, bytes });
        let sites: Vec<&Site> = std::iter::once(&CORNER).chain(&calls).collect();
        title_code::image::Image::new(&sites).refuses_other_code(&sites, place);
    }

    /// The title's own function, run on the same views: the same place as ours within what its precision loses, and the
    /// defect. It reads the view and a constant and writes the two points, nothing else.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_title_s_own_corners_swing_and_ours_do_not() {
        #[repr(C, align(16))]
        struct Point([f32; 4]);

        if !(std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma")) {
            println!("SKIP: this processor cannot run the title's code");
            return;
        }
        let base = crate::engine::program_tests::lay_out().base;
        // SAFETY: the program of this build, of which only the function runs.
        unsafe { place(base) }.unwrap();
        // SAFETY: the title's function, of this signature.
        let run: Corner = unsafe { std::mem::transmute(base + CORNER.at) };
        let ask = |run: Corner, view: &View, at: [f32; 2]| {
            let (mut near, mut far) = (Point([0.0; 4]), Point([0.0; 4]));
            // SAFETY: a whole view and two points of the test's.
            unsafe { run(view.0.as_ptr(), at[0], at[1], &raw mut near.0, &raw mut far.0) };
            (near.0, far.0)
        };
        let mut apart = 0.0f32;
        let title = swing(|view, at| {
            let ((near, far), (same, better)) = (ask(run, view, at), ask(corner, view, at));
            assert_eq!(near, same, "the near point is the title's");
            assert_eq!(better, ours(view, at));
            apart = (0..3).map(|i| (far[i] - better[i]).abs()).fold(apart, f32::max);
            far
        });
        let steady = swing(ours);
        println!("a still camera's far corners move by {title} units in the title, {steady} here; at most {apart} apart");
        assert!(title > 10.0 * TRULY, "the defect: {title} units");
        assert!(steady < TRULY, "{steady} units");
        assert!(apart < 2000.0, "the same corner: {apart} units apart");
    }
}
