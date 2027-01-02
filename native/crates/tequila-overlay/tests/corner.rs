//! F9's panel goes to the corner that is asked for while it shows. (One test: the panels are the whole program's.)
use std::time::{Duration, Instant};

use tequila_overlay::overlay::{self, Laid, perf};

const SIZE: [u32; 2] = [1920, 1080];

/// The panel, once its thread has painted it. (Frames have it do so.)
fn panel() -> Laid {
    let began = Instant::now();
    loop {
        tequila_overlay::frame(1);
        if let Some(laid) = overlay::lay(SIZE).pop() {
            return laid;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "no panel");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_figures_move_to_another_corner_at_once() {
    tequila_overlay::tell(tequila_overlay::Now::default());
    for size in [perf::Size::of(1), perf::Size::of(3)] {
        perf::set_size(size);
        tequila_overlay::second(None);
        // (In the upper left corner, as far from the edge as it is anywhere.)
        let [inset, top] = panel().at;
        for (corner, [right, bottom]) in [(1, [true, false]), (2, [false, true]), (3, [true, true]), (0, [false, false])] {
            overlay::ask_panel_corner(corner);
            // (The very next picture has it there.)
            let Laid { at, image } = panel();
            let far = [0, 1].map(|i| SIZE[i] - image.size[i] - inset);
            let want = [if right { far[0] } else { inset }, if bottom { far[1] } else { top }];
            assert_eq!((at, overlay::panel_corner()), (want, [right, bottom]), "{corner}");
        }
    }
}
