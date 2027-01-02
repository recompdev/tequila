//! Pause map raster size. Keep the engine's layout, camera, input and HUD in logical pixels.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::desc::Stage;
use super::pack::Pack;
use super::textures::{DEPTH, Shape, TARGET, UNORDERED};

pub(super) const COMPOSITE: u64 = 0xa81e_f4e3_589a_e3fa;
static LAYOUT: OnceLock<Layout> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    logical: [u32; 2],
    physical: [u32; 2],
}

// Only the known composite reads the projection rows described below. Leave swaps alone.
fn supported(pack: &Pack) -> bool {
    const PIXEL: [u8; 16] = 0x6478ed9e_c5f6b839_f044cf37_ac2a78fe_u128.to_be_bytes();
    const QUAD: [u8; 16] = 0xbf618591_acc08ad2_0d5e80ee_d25c5e36_u128.to_be_bytes();
    pack.stable()
        && [(Stage::Pixel, PIXEL), (Stage::Quad, QUAD)]
            .into_iter()
            .all(|(stage, digest)| {
                pack.find(COMPOSITE, stage)
                    .is_some_and(|p| p.code.get(4..20) == Some(&digest[..]))
            })
}

// The interface is installed before the renderer can check the map shader.
pub(crate) fn requested() -> bool {
    std::env::var("LARP_PC_MAP_RESOLUTION").as_deref() == Ok("1")
}

pub(super) fn install(pack: &Pack) {
    if !requested() {
        return;
    }
    let Some((w, h)) = crate::settings::output() else {
        return;
    };
    let (x, y) = crate::engine::wide::plane().unwrap_or((3840, 2160));
    let Some(layout) = Layout::new([x, y], [w, h]) else {
        return;
    };
    if !supported(pack) {
        tracing::warn!("pause map: unknown composite or shader swap, keeping the original targets");
        return;
    }
    if LAYOUT.set(layout).is_ok() {
        tracing::info!("pause map: {w}x{h} targets for the {x}x{y} interface");
    }
}

pub(super) fn current() -> Option<&'static Layout> {
    LAYOUT.get()
}

impl Layout {
    fn new([w, h]: [u32; 2], [x, y]: [u32; 2]) -> Option<Self> {
        // Allow a pixel of rounding in wide layouts. Never stretch a letterboxed plane.
        if x == 0
            || y == 0
            || w <= x
            || h <= y
            || w.max(h) > 16384
            || (w * y).abs_diff(h * x) > x.max(y)
        {
            return None;
        }
        Some(Self {
            logical: [w, h],
            physical: [x, y],
        })
    }

    // In captures the map opens with a BGRA colour/depth pair, then three plain
    // BGRA layers up to two frames later. These formats alone don't identify the
    // map. In particular the RGBA HUD has its own depth at the same logical size.
    pub(super) fn accepts(
        &self,
        s: Shape,
        tiling: u32,
        frame: u64,
        colour_frame: &AtomicU64,
    ) -> bool {
        if (s.width, s.height) != (self.logical[0].into(), self.logical[1])
            || (s.dimension, s.depth, s.mips, s.samples, tiling) != (3, 1, 1, 1, 0)
        {
            return false;
        }
        match (s.format, s.flags) {
            (87, flags) if flags == TARGET | UNORDERED => {
                colour_frame.store(frame, Relaxed);
                true
            }
            (87, TARGET) => frame
                .checked_sub(colour_frame.load(Relaxed))
                .is_some_and(|age| age <= 2),
            (19, DEPTH) => colour_frame.load(Relaxed) == frame,
            _ => false,
        }
    }

    pub(super) fn physical(&self, s: Shape) -> Shape {
        Shape {
            width: self.physical[0].into(),
            height: self.physical[1],
            ..s
        }
    }

    pub(super) fn logical(&self, s: Shape) -> Shape {
        Shape {
            width: self.logical[0].into(),
            height: self.logical[1],
            ..s
        }
    }

    pub(super) fn viewport(&self, mut v: [u32; 6]) -> [u32; 6] {
        for (i, value) in v[..4].iter_mut().enumerate() {
            let axis = i % 2;
            *value = (f32::from_bits(*value) * self.physical[axis] as f32
                / self.logical[axis] as f32)
                .to_bits();
        }
        v
    }

    fn edge(&self, p: u32, axis: usize) -> u32 {
        let size = self.logical[axis];
        (p.min(size) * self.physical[axis] + size / 2) / size
    }

    pub(super) fn scissor(&self, rect: [i32; 4]) -> [i32; 4] {
        std::array::from_fn(|i| self.edge(rect[i].max(0) as u32, i % 2) as i32)
    }

    pub(super) fn copy_box(&self, dst: &mut [u32; 2], src: &mut [u32; 6]) -> bool {
        let whole = src[..3] == src[3..];
        for axis in 0..2 {
            dst[axis] = self.edge(dst[axis], axis);
            if !whole {
                src[axis] = self.edge(src[axis], axis);
                src[axis + 3] = self
                    .edge(src[axis + 3], axis)
                    .min(src[axis] + self.physical[axis] - dst[axis]);
                if src[axis + 3] <= src[axis] {
                    return false;
                }
            }
        }
        true
    }

    // The composite projects UV * texture dimensions through these two rows. Compensate
    // for the smaller texture only here. Its sampling offsets still use physical texels.
    pub(super) fn project(&self, constants: &mut [u32]) {
        for (axis, row) in [112 / 4, 128 / 4].into_iter().enumerate() {
            let scale = self.logical[axis] as f32 / self.physical[axis] as f32;
            for component in [0, 1, 3] {
                let word = &mut constants[row + component];
                *word = (f32::from_bits(*word) * scale).to_bits();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        Layout::new([3840, 2160], [2560, 1440]).unwrap()
    }

    #[test]
    fn only_downscale_matching_planes() {
        for output in [[1920, 1080], [2560, 1440]] {
            assert!(Layout::new([3840, 2160], output).is_some());
        }
        assert!(Layout::new([5160, 2160], [3440, 1440]).is_some());
        for output in [
            [0, 0],
            [3840, 2160],
            [7680, 4320],
            [2560, 1080],
            [1920, 1200],
        ] {
            assert!(Layout::new([3840, 2160], output).is_none());
        }
    }

    #[test]
    fn launcher_outputs_use_their_own_ui_plane() {
        for (w, h) in [
            (1920, 1080),
            (2560, 1440),
            (1920, 1200),
            (2560, 1080),
            (3440, 1440),
            (3840, 1080),
            (5120, 1440),
            (1600, 1200),
        ] {
            let (x, y) = larp_game::settings::ui_plane(w, h);
            let layout = Layout::new([x, y], [w, h]).expect("a larger plane of the same shape");
            assert_eq!(
                layout.scissor([0, 0, x as i32, y as i32]),
                [0, 0, w as i32, h as i32]
            );
            let mut dst = [0, 0];
            let mut src = [0, 0, 0, x, y, 1];
            assert!(layout.copy_box(&mut dst, &mut src));
            assert_eq!(src, [0, 0, 0, w, h, 1]);
        }
        let (x, y) = larp_game::settings::ui_plane(3840, 2160);
        assert!(Layout::new([x, y], [3840, 2160]).is_none());
    }

    #[test]
    fn rounded_planes_and_invalid_dimensions() {
        assert!(Layout::new([3841, 2160], [1920, 1080]).is_some());
        assert!(Layout::new([3845, 2160], [1920, 1080]).is_none());
        assert!(Layout::new([32768, 18432], [1920, 1080]).is_none());
        assert!(Layout::new([3840, 2160], [0, 1080]).is_none());
        assert!(Layout::new([3840, 2160], [1920, 0]).is_none());
    }

    #[test]
    fn map_pair_and_layers_leave_hud_and_unrelated_depth_alone() {
        let l = layout();
        let frame = AtomicU64::new(u64::MAX);
        let hud = Shape {
            dimension: 3,
            width: 3840,
            height: 2160,
            depth: 1,
            samples: 1,
            mips: 1,
            format: 28,
            flags: TARGET | UNORDERED,
        };
        let colour = Shape { format: 87, ..hud };
        let layer = Shape {
            flags: TARGET,
            ..colour
        };
        let depth = Shape {
            format: 19,
            flags: DEPTH,
            ..hud
        };
        assert!(!l.accepts(hud, 0, 1, &frame));
        assert!(!l.accepts(depth, 0, 1, &frame));
        assert!(!l.accepts(layer, 0, 1, &frame));
        assert!(!l.accepts(colour, 0x100, 2, &frame));
        assert!(!l.accepts(Shape { mips: 2, ..colour }, 0, 2, &frame));
        assert!(!l.accepts(
            Shape {
                samples: 4,
                ..colour
            },
            0,
            2,
            &frame
        ));
        assert!(l.accepts(colour, 0, 3, &frame));
        assert!(l.accepts(depth, 0, 3, &frame));
        assert!(!l.accepts(depth, 0, 4, &frame));
        for f in 3..=5 {
            assert!(l.accepts(layer, 0, f, &frame));
        }
        assert!(!l.accepts(layer, 0, 6, &frame));
        let actual = l.physical(colour);
        assert_eq!((actual.width, actual.height), (2560, 1440));
        assert_eq!(l.logical(actual), colour);
    }

    #[test]
    fn raster_edges_and_copies_stay_inside_the_target() {
        let l = layout();
        let v = [0., 0., 3840., 2160., 0.25, 1.].map(f32::to_bits);
        assert_eq!(
            l.viewport(v).map(f32::from_bits),
            [0., 0., 2560., 1440., 0.25, 1.]
        );
        assert_eq!(l.scissor([-1, 3, 3842, 2157]), [0, 2, 2560, 1438]);
        let mut dst = [1920, 1080];
        let mut src = [0, 0, 0, 3840, 2160, 1];
        assert!(l.copy_box(&mut dst, &mut src));
        assert_eq!(dst, [1280, 720]);
        assert_eq!(src, [0, 0, 0, 1280, 720, 1]);
        assert!(l.copy_box(&mut [0, 0], &mut [0; 6]));
        assert!(!l.copy_box(&mut [0, 0], &mut [1, 1, 0, 2, 2, 1]));
    }

    #[test]
    fn projection_uses_logical_pixels_without_changing_sampling() {
        let mut words = [1f32.to_bits(); 44];
        layout().project(&mut words);
        for (i, value) in words.into_iter().enumerate() {
            let projected = matches!(i, 28 | 29 | 31 | 32 | 33 | 35);
            assert_eq!(f32::from_bits(value), if projected { 1.5 } else { 1.0 });
        }
    }

    #[test]
    fn known_pack_has_the_expected_projection_table() {
        let path = super::super::pack::tests::real();
        if !path.exists() {
            return;
        }
        let pack = Pack::open(&path).unwrap();
        assert!(supported(&pack));
        for stage in [Stage::Pixel, Stage::Quad] {
            let p = pack.program(COMPOSITE, stage).unwrap();
            assert!(p.bindings.words.iter().any(|(i, source)| {
                *i == 8 && matches!(source, super::super::plan::Source::Table { slot: 0, .. })
            }));
        }
    }
}
