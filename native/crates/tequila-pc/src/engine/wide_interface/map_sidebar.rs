//! The 4:3 map menu has a full-height parent, but its background stays centred
//! at y=360 on the 3840x2880 interface. The list and its hit boxes are separate.
use std::sync::Once;

// Case-sensitive widget names observed together in the map's UI tree. The
// background is wider than its visible area as it slides in from the left.
pub(super) const FILL: u32 = 0x8079_b4e1;
pub(super) const PANEL: u32 = 0x64f3_2397;
const INTERFACE: (u32, u32) = (3840, 2880);
const DESIGN: [f32; 2] = [1280.0, 2160.0];

pub(super) fn supported((w, h): (u32, u32), interface: (u32, u32)) -> bool {
    interface == INTERFACE && w != 0 && u64::from(w) * 3 == u64::from(h) * 4
}

// Called only for FILL inside PANEL. Change the fill in local coordinates on
// every rebuild, even when the map isn't processing input during a transition.
pub(super) fn background(from: &mut [f32; 2], size: &mut [f32; 2]) {
    static LOGGED: Once = Once::new();
    static OTHER: Once = Once::new();
    let height = INTERFACE.1 as f32;
    if *from == [0.0, 0.0] && *size == DESIGN {
        from[1] = (DESIGN[1] - height) * 0.5;
        size[1] = height;
        LOGGED.call_once(|| tracing::info!("map sidebar: extended {FILL:#010x} from 1280x2160 to 1280x2880 at y=-360"));
    } else if size[1] != height {
        OTHER.call_once(|| tracing::info!("map sidebar: unexpected fill {FILL:#010x} origin={from:?} size={size:?}, left unchanged"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_observed_four_three_interface() {
        assert!(supported((1600, 1200), INTERFACE));
        assert!(supported((1280, 960), INTERFACE));
        assert!(!supported((1600, 1200), (3840, 2160)));
        for size in [(0, 0), (1920, 1080), (1920, 1200), (2560, 1080), (3840, 1080)] {
            assert!(!supported(size, INTERFACE));
        }
    }

    #[test]
    fn each_menu_rebuild_fills_the_parent_without_moving_the_sides() {
        for _ in 0..4 {
            let mut from = [0.0, 0.0];
            let mut size = [1280.0, 2160.0];
            background(&mut from, &mut size);
            assert_eq!(360.0 + from[1], 0.0);
            assert_eq!(360.0 + from[1] + size[1], 2880.0);
            assert_eq!((from[0], size[0]), (0.0, 1280.0));
            let filled = (from, size);
            background(&mut from, &mut size);
            assert_eq!((from, size), filled);
        }
    }

    #[test]
    fn leave_different_fills_and_offsets_alone() {
        for (mut from, mut size) in [
            ([0., 0.], [1072., 2160.]),
            ([0., 0.], [1088., 2160.]),
            ([0., 0.], [822., 1152.]),
            ([0., 0.], [1280., 2880.]),
            ([0., 360.], DESIGN),
            ([1., 0.], DESIGN),
        ] {
            let old = (from, size);
            background(&mut from, &mut size);
            assert_eq!((from, size), old);
        }
    }

    #[test]
    #[ignore = "needs the isolated program (TEQUILA_TEST_LAID)"]
    fn solid_rectangle_calls_fit_the_test_build() {
        let file = std::fs::read(std::env::var_os("TEQUILA_TEST_LAID").unwrap()).unwrap();
        let laid = crate::engine::program_tests::laid_out(&file);
        // SAFETY: a private in-memory copy, never executed.
        let parts = unsafe { super::super::put(laid.base, (1600, 1200), INTERFACE, false) };
        if std::env::var("LARP_PC_MAP_RESOLUTION").as_deref() == Ok("1") {
            assert_eq!(parts, [("map sidebar: 4:3 map menu background", Ok(()))]);
        } else {
            assert!(parts.is_empty());
        }
    }
}
