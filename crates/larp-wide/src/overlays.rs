//! The pictures and films that screen effects lay over the finished frame.
//!
//! There are up to 16 of them, each with a place and a size in shares of the screen, made for one
//! of 16:9. Title cards ("CHAPTER I", a mission's name) are such pictures, in the middle and clear
//! of the top and bottom; they are given the width they have at 16:9. What reaches the top or
//! bottom is a tint or a rim for the whole screen and stays; what points from one place to another
//! (the marks of a hit) has its shape worked out by the title from the screen's own. A picture for
//! the whole screen with a shape to keep (a camera's frame, the "PAUSE" of the phone's camera)
//! covers it at the size it has at 16:9 ([`SHAPED`]).

use crate::{Loader, PAGE_ASPECT, Put, aspect, put, title};

pub const PART: &str = "title cards and cameras' frames have the shape they have at 16:9";

/// The call that makes a frame's layer from a running effect's, and what it
/// calls. In a layer: its size (two shares of the screen), its picture (a
/// texture) and its film.
const LAYER_SITE: usize = 0x0020_adcb;
const LAYER: usize = 0x0020_afa0;
const LAYER_SIZE: usize = 0x10;
/// In a running effect: whether it points between two places, and those.
const POINTS: usize = 0x57;
const POINTS_FROM: usize = 0x60;
const POINTS_TO: usize = 0x70;
/// The scale and the offset of its picture's coordinates, and how those past
/// the picture's edge are read (0: as the edge itself, 1: as the picture again,
/// 3: black).
const LAYER_UV_SCALE: usize = 0x30;
const LAYER_UV_OFFSET: usize = 0x40;
const LAYER_PAST_EDGE: usize = 0x60;
const LAYER_PICTURE: usize = 0x90;
const LAYER_FILM: usize = 0x9c;

/// The share of its width that a layer keeps on a screen of this shape.
fn layer_share(screen: f32) -> Option<f32> {
    let share = PAGE_ASPECT / screen;
    (0.05..0.99).contains(&share).then_some(share)
}

/// Whether a layer is a card: in the middle, clear of the top and bottom.
/// (The screen is -1 to 1 each way, a size of 1 all of it.)
fn is_card(at: [f32; 2], size: [f32; 2]) -> bool {
    at[0].abs() < 0.01 && at[1].abs() + size[1].abs() < 0.99
}

/// How a picture for the whole screen keeps its shape on a wider one: it stands
/// in the 16:9 middle, and to its sides there is
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fit {
    /// its edges, carried on (a viewfinder's are clear, black or a bar).
    Edges,
    /// black, like the frame that it is.
    Black,
    /// the picture again (noise, streaks of light).
    Again,
    /// what the effect has there: a pattern repeated anyway, now more times.
    Tiles,
}

/// The pictures of the phone's camera filters and of the cameras' viewfinders
/// that have a shape to keep, by joaat of their name. Those that are not here
/// cover the screen as they are: plain gradients, soft spots of light, and the
/// old television's frame (`nostalgia`), which the title draws before it makes
/// the blurred sides from the picture: kept narrow, it would black them out.
#[rustfmt::skip]
const SHAPED: [(u32, Fit); 32] = [
    (0x3164_2c4e, Fit::Edges), // photomode_overlays_rewind01_add ("PAUSE")
    (0xaa61_a4dd, Fit::Black), // photomode_overlays_vinyl04_add
    (0xafe2_b221, Fit::Black), // photomode_overlays_vinyl05_alpha
    (0x7a22_19ef, Fit::Again), // photomode_overlays_foundfootage01
    (0xf90f_17c7, Fit::Again), // photomode_overlays_foundfootage02
    (0x2583_f0b0, Fit::Again), // photomode_overlays_foundfootage03
    (0x1bc9_dd3c, Fit::Again), // photomode_overlays_foundfootage04
    (0x3342_8f87, Fit::Again), // photomode_overlays_oceanbeach01_add
    (0xc89d_3a8c, Fit::Again), // photomode_overlays_oceanbeach02_add
    (0x76e7_589e, Fit::Again), // photomode_overlays_oceanbeach03_add
    (0x8796_4a61, Fit::Again), // photomode_overlays_oceanbeach04_add
    (0x459e_3607, Fit::Tiles), // overlay_screenpixels_1x1_bw
    (0x2c04_9c84, Fit::Tiles), // overlay_screenpixels_1x1_rgb
    (0x0a9f_1183, Fit::Tiles), // overlay_screenpixels_2x2_bw
    (0x8e9e_766f, Fit::Tiles), // overlay_screenpixels_2x2_rgb
    (0x3f66_bb04, Fit::Edges), // overlay_borescopehud
    (0x4c55_d78d, Fit::Edges), // overlay_camviewfindercoochie
    (0x4a07_2da5, Fit::Edges), // overlay_camviewfindergopro
    (0x5204_0735, Fit::Edges), // overlay_camviewfinderlivetv
    (0x3a3a_7d86, Fit::Edges), // overlay_camviewfinderpro
    (0xdd9d_bdeb, Fit::Edges), // overlay_camviewfindersmartglass
    (0x2c52_8828, Fit::Edges), // overlay_camviewfindertmi
    (0xc167_7860, Fit::Edges), // overlay_cctv_generic01
    (0xebd1_4d2f, Fit::Edges), // overlay_cctv_generic02
    (0xf65a_6241, Fit::Edges), // overlay_cctv_generic03
    (0x912c_17e6, Fit::Edges), // overlay_cctv_generic04
    (0xc627_eb95, Fit::Edges), // overlay_droneui_generic
    (0x08e0_2cda, Fit::Edges), // overlay_doorpeephole
    (0x4e4b_d758, Fit::Edges), // overlay_doorpeephole_clb_deal_ext
    (0x229a_747b, Fit::Edges), // overlay_phonescreen
    (0x62b9_42cd, Fit::Edges), // overlay_phonescreenrecord
    (0xa1fb_c64d, Fit::Edges), // overlay_scubagoggles
];

/// The scale and offset across a picture that keep its shape on a screen on
/// which 16:9 is `share` of the width, from those it has.
fn fitted(share: f32, scale: f32, offset: f32) -> (f32, f32) {
    (scale / share, offset + scale * 0.5 * (1.0 - 1.0 / share))
}

/// In place of the call that makes a frame's layer from a running effect's.
unsafe extern "system" fn layer(running: usize, layer: usize, films: usize) -> usize {
    // SAFETY: the title's arguments, at its call; the layer is the caller's,
    // filled by the original.
    unsafe {
        let original: unsafe extern "system" fn(usize, usize, usize) -> usize = title(LAYER);
        let result = original(running, layer, films);
        let Some(share) = layer_share(aspect()) else {
            return result;
        };
        let picture = ((layer + LAYER_PICTURE) as *const usize).read_unaligned();
        let film = ((layer + LAYER_FILM) as *const u32).read_unaligned();
        if picture == 0 && film == 0 {
            return result;
        }
        let size = (layer + LAYER_SIZE) as *mut f32;
        let width = size.read_unaligned();
        let points = ((running + POINTS) as *const u8).read() == 1
            && ((running + POINTS_FROM) as *const [f32; 2]).read_unaligned()
                != ((running + POINTS_TO) as *const [f32; 2]).read_unaligned();
        let card = !points
            && is_card(
                (layer as *const [f32; 2]).read_unaligned(),
                [width, size.add(1).read_unaligned()],
            );
        // What the effect's file says: which picture.
        let made_from = (running as *const usize).read_unaligned();
        let name = if made_from == 0 {
            0
        } else {
            ((made_from + 0x10) as *const u32).read_unaligned()
        };
        if !card
            && !points
            && (width.abs() - 1.0).abs() < 0.01
            && let Some(&(_, fit)) = SHAPED.iter().find(|p| p.0 == name)
        {
            let scale = (layer + LAYER_UV_SCALE) as *mut f32;
            let offset = (layer + LAYER_UV_OFFSET) as *mut f32;
            let (s, o) = fitted(share, scale.read_unaligned(), offset.read_unaligned());
            scale.write_unaligned(s);
            offset.write_unaligned(o);
            let past_edge = (layer + LAYER_PAST_EDGE) as *mut u32;
            match fit {
                Fit::Edges => past_edge.write_unaligned(0),
                Fit::Again => past_edge.write_unaligned(1),
                Fit::Black => past_edge.write_unaligned(3),
                Fit::Tiles => {}
            }
        }
        if card {
            size.write_unaligned(width * share);
        }
        result
    }
}

/// # Safety
/// As [`crate::install`].
pub(crate) unsafe fn install(base: usize, loader: &Loader) -> Result<(), String> {
    let ours = layer as *const () as usize;
    // SAFETY: by contract; ours has the signature of the function it stands in for.
    unsafe { put(base, loader, vec![Put::Call(LAYER_SITE, LAYER, ours)]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call_code;

    #[test]
    fn a_layer_keeps_the_width_it_has_at_16_by_9() {
        assert!((layer_share(32.0 / 9.0).unwrap() - 0.5).abs() < 1e-5);
        assert!((layer_share(3440.0 / 1440.0).unwrap() - 0.7442).abs() < 1e-3);
        assert!(layer_share(16.0 / 9.0).is_none());
        assert!(layer_share(16.0 / 10.0).is_none());
    }

    #[test]
    fn a_picture_for_the_whole_screen_keeps_its_shape() {
        for share in [0.5, 0.75] {
            let (scale, offset) = fitted(share, 1.0, 0.0);
            // The 16:9 middle shows all of the picture.
            assert!(((0.5 - share / 2.0) * scale + offset).abs() < 1e-5);
            assert!(((0.5 + share / 2.0) * scale + offset - 1.0).abs() < 1e-5);
        }
        // What the effect itself does to its picture stays.
        let (scale, offset) = fitted(0.5, 0.8, 0.1);
        assert!(
            (0.25 * scale + offset - 0.1).abs() < 1e-5
                && (0.75 * scale + offset - 0.9).abs() < 1e-5
        );
        assert_eq!(
            SHAPED.len(),
            SHAPED
                .iter()
                .map(|p| p.0)
                .collect::<std::collections::HashSet<_>>()
                .len()
        );
    }

    #[test]
    fn title_cards_are_told_from_tints_and_rims() {
        // CHAPTER I, a mission's name, the wide one after the credits.
        assert!(is_card([0.0, 0.0], [0.5, 0.25]));
        assert!(is_card([0.0, 0.1], [0.5, 0.5]));
        assert!(is_card([0.0, 0.0], [1.0, 0.25]));
        // The tint over the whole screen, a corner's rim, a hit's marks.
        assert!(!is_card([0.0, 0.0], [1.0, 1.0]));
        assert!(!is_card([0.719, 0.5], [0.281, -0.5]));
        assert!(!is_card([0.020, -1.035], [0.146, 0.521]));
    }

    #[test]
    fn the_call_is_the_titles() {
        assert_eq!(call_code(LAYER_SITE, LAYER), [0xe8, 0xd0, 0x01, 0x00, 0x00]);
    }
}
