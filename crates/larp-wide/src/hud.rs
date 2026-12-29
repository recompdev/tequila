//! What is in the HUD and the menus, on a stage as wide as the picture.
//!
//! The title lays the contents of its HUD and menus out inside safe zones, and leaves backgrounds,
//! fades, blur and the map outside of them. One function arranges what is in each of them: it takes
//! `(1 - X) * width` off the stage, half on each side, X being the player's Safe Zone. Here X is a
//! share of the 16:9 middle of the stage and not of all of it, so contents stay 16:9 while
//! everything else fills the screen. It is worked out from the width and the height of the surface
//! that is laid out: any shape comes out exact, and interface drawn to a picture of 16:9 is left as
//! it was.
//!
//! Three grids are made for a stage of 3840 and nothing else: the dark band behind the pause menu's
//! tabs, the page that asks before something is done, and the phone's camera.

use std::sync::atomic::{AtomicUsize, Ordering::Acquire};

use crate::{
    Loader, PAGE, PAGE_ASPECT, Put, aspect, edges, function, put, stage, title, wide_page,
};

pub const PART: &str = "what is in the HUD and the menus stands in the 16:9 middle";
pub const GRIDS: &str = "the menus' band, questions and the phone's camera fit the picture";

/// `vsubss xmm1, xmm0, [rdi+0x1f0]`: 1 - X, with xmm0 = 1, xmm8 the stage's width, xmm9 its height,
/// rdi the safe zone. rax, xmm2 and the flags are dead.
const SAFE_X: usize = 0x005c_6269;
const SAFE_X_CODE: [u8; 8] = [0xc5, 0xfa, 0x5c, 0x8f, 0xf0, 0x01, 0x00, 0x00];

/// joaat("safeframe_hud"), the style of just the three safe zones that hold marks of points in the
/// world (the compass, points of interest, prompts). Those belong over the point they mark, so they
/// keep the whole width.
const WORLD_STYLE: u32 = 0xa1a0_8c01;

static WIDEST: f32 = PAGE_ASPECT;

/// The code in the place of [`SAFE_X_CODE`]: xmm1 = 1 - X * min(1, `widest` * height / width), and
/// 1 - X for a safe zone of style `skip`.
fn safe_x_stub(widest: usize, skip: u32) -> Vec<u8> {
    let mut code = vec![0xc5, 0xf8, 0x28, 0xd0]; // vmovaps xmm2, xmm0
    code.extend([0x81, 0xbf, 0x2c, 0x01, 0x00, 0x00]); // cmp dword [rdi+0x12c], skip
    code.extend(skip.to_le_bytes());
    code.extend([0x74, 0x17]); // je done
    code.extend([0x48, 0xb8]); // mov rax, widest
    code.extend((widest as u64).to_le_bytes());
    code.extend([0xc5, 0xb2, 0x59, 0x10]); // vmulss xmm2, xmm9, [rax]
    code.extend([0xc4, 0xc1, 0x6a, 0x5e, 0xd0]); // vdivss xmm2, xmm2, xmm8
    code.extend([0xc5, 0xea, 0x5d, 0xd0]); // vminss xmm2, xmm2, xmm0
    // done:
    code.extend([0xc5, 0xea, 0x59, 0x97, 0xf0, 0x01, 0x00, 0x00]); // vmulss xmm2, xmm2, [rdi+0x1f0]
    code.extend([0xc5, 0xfa, 0x5c, 0xca]); // vsubss xmm1, xmm0, xmm2
    code.push(0xc3);
    code
}

/// # Safety
/// As [`crate::install`].
pub(crate) unsafe fn install(base: usize, loader: &Loader) -> Result<(), String> {
    let stub = safe_x_stub(&raw const WIDEST as usize, WORLD_STYLE);
    // SAFETY: by contract; whole instructions that no branch enters inside, and the code keeps
    // every register that is read after it.
    unsafe { put(base, loader, vec![Put::Stub(SAFE_X, &SAFE_X_CODE, stub)]) }
}

/// A grid's measure (rcx: the grid; the room it has; its size), and the look-up of a column's
/// definition by the grid's parameters and the column's number.
const GRID_MEASURE: usize = 0x007b_d800;
const GRID_MEASURE_CODE: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
];
const GRID_COLUMN: usize = 0x007b_e880;
/// In a grid: its parameters, and its columns' widths (how many, where).
const GRID_PARAMETERS: usize = 0xe8;
const GRID_WIDTHS: usize = 0x1c4;
/// The width its layout gives it.
const GRID_OWN_WIDTH: usize = 0x48;
/// In an element: how far its left and right sides stand off from its room's.
const MARGIN_LEFT: usize = 0x30;
const MARGIN_RIGHT: usize = 0x38;
/// What stands in an element (how many, where they are listed).
const CHILDREN: usize = 0x16c;

static GRID_MEASURE_ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// A grid column's definition: its size, the least and the most it may be, and what the size is
/// (1: pixels, 2: a share of the room that is left).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Column {
    size: f32,
    least: f32,
    most: f32,
    kind: u32,
}
const PIXELS: u32 = 1;
const SHARE: u32 = 2;

/// The phone's camera (`GRD_Camera`, the only grid of this shape): a pale bar of 840 pixels at each
/// side and what is left, 2160 at 16:9, for the photo. On a wider stage the bars end short of the
/// photo, which is as wide as the stage is high. The columns that say the same and hold at any
/// width: the photo's own, and the rest for the bars.
fn photo_columns(columns: [Column; 3], height: f32) -> Option<[Column; 3]> {
    let bar = |c: &Column| c.kind == PIXELS && c.size == 840.0;
    (bar(&columns[0]) && columns[1].kind != PIXELS && bar(&columns[2])).then(|| {
        let share = |c: Column| Column {
            size: 1.0,
            kind: SHARE,
            ..c
        };
        let photo = Column {
            size: height,
            kind: PIXELS,
            ..columns[1]
        };
        [share(columns[0]), photo, share(columns[2])]
    })
}

/// The page that asks before something is done ("LOAD SAVED GAME?", "EXIT PHOTO STUDIO?",
/// `GRD_ModalContent`; the only grid of this shape): 3840 by 2160, stretched to the stage, its
/// columns shares of 128, 1920 (the text) and 1696. On a wider stage its text comes out as much
/// wider. The grid gets the picture's shape, so that nothing is stretched and its band still goes
/// from side to side; the text keeps its column, which begins where the menus do: at the screen's
/// edge, or at the 16:9 middle's.
///
/// Gives the columns for that, also if they are these already (new pages can have them from an
/// earlier one).
fn question_columns(columns: [Column; 3], aspect: f32, edges: bool) -> Option<[Column; 3]> {
    const TITLE: [f32; 3] = [128.0, 1920.0, 1696.0];
    if aspect <= PAGE_ASPECT || columns.iter().any(|c| c.kind != SHARE) {
        return None;
    }
    let more = TITLE.iter().sum::<f32>() * (aspect / PAGE_ASPECT - 1.0);
    let left = if edges { 0.0 } else { more / 2.0 };
    let wide = [TITLE[0] + left, TITLE[1], TITLE[2] + more - left];
    let sizes = columns.map(|c| c.size);
    (sizes == TITLE || sizes == wide).then(|| {
        std::array::from_fn(|i| Column {
            size: wide[i],
            ..columns[i]
        })
    })
}

/// The dark band behind the pause menu's tabs (`RECT_Header_Background`, the first thing in the
/// only grid of 3840 by 368) goes 4 past both sides of a stage of 16:9. How far it stands off to go
/// as far past a stage of this width.
fn band_margin(grid: [f32; 2], margins: [f32; 2], width: f32) -> Option<f32> {
    let more = width - PAGE[0];
    (grid == [PAGE[0], 368.0] && margins == [-4.0, -4.0] && more > 0.0).then_some(-4.0 - more / 2.0)
}

/// In the place of a grid's measure.
unsafe extern "system" fn grid_measure(grid: *mut u8, room: usize, size: *mut f32) -> usize {
    // SAFETY: the title's arguments; the look-up is the title's own and gives null for a column
    // that is not there.
    unsafe {
        let own = grid.add(GRID_OWN_WIDTH).cast::<[f32; 2]>().read_unaligned();
        if own == [PAGE[0], 368.0] && grid.add(CHILDREN).cast::<u32>().read_unaligned() > 0 {
            let children = grid
                .add(CHILDREN + 4)
                .cast::<*const *mut u8>()
                .read_unaligned();
            let first = children.read_unaligned();
            let left = first.wrapping_add(MARGIN_LEFT).cast::<f32>();
            let right = first.wrapping_add(MARGIN_RIGHT).cast::<f32>();
            if !first.is_null() {
                let margins = [left.read_unaligned(), right.read_unaligned()];
                if let Some(margin) = band_margin(own, margins, stage()[0]) {
                    left.write_unaligned(margin);
                    right.write_unaligned(margin);
                }
            }
        }
        let widths = grid.add(GRID_WIDTHS).cast::<u32>().read_unaligned();
        let parameters = grid.add(GRID_PARAMETERS).cast::<usize>().read_unaligned();
        let stored = grid
            .add(GRID_WIDTHS + 4)
            .cast::<*mut f32>()
            .read_unaligned();
        if widths == 3 && parameters != 0 && !stored.is_null() {
            let column: unsafe extern "system" fn(usize, usize) -> *mut Column = title(GRID_COLUMN);
            let at = [
                column(parameters, 0),
                column(parameters, 1),
                column(parameters, 2),
            ];
            if at.iter().all(|c| !c.is_null()) {
                let now = at.map(|c| c.read_unaligned());
                let question = question_columns(now, aspect(), edges());
                let own = grid.add(GRID_OWN_WIDTH).cast::<f32>();
                if question.is_some() && own.read_unaligned() == PAGE[0] {
                    // Its own for the passes to come, the room for this one.
                    own.write_unaligned(wide_page(aspect()));
                    if size.read_unaligned() == PAGE[0] {
                        size.write_unaligned(wide_page(aspect()));
                    }
                }
                if let Some(new) = question.or_else(|| photo_columns(now, stage()[1])) {
                    for (i, (to, column)) in at.into_iter().zip(new).enumerate() {
                        to.write_unaligned(column);
                        if column.kind == PIXELS {
                            stored.add(i).write_unaligned(column.size);
                        }
                    }
                }
            }
        }
        let original: unsafe extern "system" fn(*mut u8, usize, *mut f32) -> usize =
            function(GRID_MEASURE_ORIGINAL.load(Acquire));
        original(grid, room, size)
    }
}

/// # Safety
/// As [`crate::install`].
pub(crate) unsafe fn install_grids(base: usize, loader: &Loader) -> Result<(), String> {
    let ours = grid_measure as *const () as usize;
    let measure = Put::Detour(
        GRID_MEASURE,
        &GRID_MEASURE_CODE,
        ours,
        &GRID_MEASURE_ORIGINAL,
    );
    // SAFETY: by contract; the first instructions of a function, without a relative one.
    unsafe { put(base, loader, vec![measure]) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_keeps_the_width_of_its_text() {
        let column = |size| Column {
            size,
            least: 0.0,
            most: f32::MAX,
            kind: SHARE,
        };
        let title = [column(128.0), column(1920.0), column(1696.0)];
        // Where the text begins and ends on a stage of 3840.
        let share = 3840.0 / 3744.0;
        for aspect in [32.0f32 / 9.0, 3440.0 / 1440.0] {
            let stage = wide_page(aspect);
            for edges in [true, false] {
                let new = question_columns(title, aspect, edges).unwrap();
                let unit = stage / new.iter().map(|c| c.size).sum::<f32>();
                let left = if edges { 0.0 } else { (stage - 3840.0) / 2.0 };
                assert!((new[0].size * unit - (left + 128.0 * share)).abs() < 0.1);
                assert!((new[1].size * unit - 1920.0 * share).abs() < 0.1);
                assert_eq!(question_columns(new, aspect, edges), Some(new));
            }
        }
        assert!(question_columns(title, 16.0 / 9.0, true).is_none());
        let pixels = title.map(|c| Column { kind: PIXELS, ..c });
        assert!(question_columns(pixels, 32.0 / 9.0, true).is_none());
        assert!(question_columns([title[0], title[1], column(1.0)], 32.0 / 9.0, true).is_none());
    }

    #[test]
    fn the_pause_menus_band_goes_from_side_to_side() {
        assert_eq!(
            band_margin([3840.0, 368.0], [-4.0; 2], 7680.0),
            Some(-1924.0)
        );
        assert_eq!(band_margin([3840.0, 368.0], [-1924.0; 2], 7680.0), None);
        assert_eq!(band_margin([3840.0, 2160.0], [-4.0; 2], 7680.0), None);
        assert_eq!(band_margin([3840.0, 368.0], [-4.0; 2], 3840.0), None);
    }

    #[test]
    fn the_phone_cameras_bars_take_what_the_photo_leaves() {
        let column = |size, kind| Column {
            size,
            least: 0.0,
            most: f32::MAX,
            kind,
        };
        let title = [
            column(840.0, PIXELS),
            column(1.0, SHARE),
            column(840.0, PIXELS),
        ];
        let new = photo_columns(title, 2160.0).unwrap();
        assert_eq!(
            new,
            [
                column(1.0, SHARE),
                column(2160.0, PIXELS),
                column(1.0, SHARE)
            ]
        );
        // Changed once: what it is now is not what is looked for.
        assert!(photo_columns(new, 2160.0).is_none());
        assert!(photo_columns([title[0], title[1], column(420.0, PIXELS)], 2160.0).is_none());
        assert_eq!(size_of::<Column>(), 0x10);
    }

    /// Runs the stub on a stage of this size: how much of its width is taken off it.
    #[cfg(windows)]
    fn off(style: u32, zone: f32, [width, height]: [f32; 2]) -> f32 {
        let at = crate::lasting(&safe_x_stub(&raw const WIDEST as usize, WORLD_STYLE)).unwrap();
        let mut element = [0f32; 0x200 / 4];
        element[0x12c / 4] = f32::from_bits(style);
        element[0x1f0 / 4] = zone;
        let mut off: f32;
        // SAFETY: the stub reads the element behind rdi and writes rax and two registers.
        unsafe {
            std::arch::asm!("push rdi", "mov rdi, {of}", "call {at}", "pop rdi",
                of = in(reg) element.as_ptr(), at = in(reg) at, out("rax") _,
                inout("xmm0") 1f32 => _, out("xmm1") off, out("xmm2") _,
                in("xmm8") width, in("xmm9") height);
        }
        off
    }

    #[test]
    #[cfg(windows)]
    fn a_zone_is_a_share_of_the_middle_but_for_marks_of_the_world() {
        if !std::arch::is_x86_feature_detected!("avx") {
            return;
        }
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-5, "{a} {b}");
        for zone in [0.93, 0.95, 1.0] {
            near(off(0, zone, [7680.0, 2160.0]), 1.0 - zone / 2.0);
            near(off(0, zone, [5160.0, 2160.0]), 1.0 - zone * 3840.0 / 5160.0);
            // At 16:9 and at 16:10 as the title has it.
            near(off(0, zone, [3840.0, 2160.0]), 1.0 - zone);
            near(off(0, zone, [3840.0, 2400.0]), 1.0 - zone);
            near(off(WORLD_STYLE, zone, [7680.0, 2160.0]), 1.0 - zone);
        }
    }
}
