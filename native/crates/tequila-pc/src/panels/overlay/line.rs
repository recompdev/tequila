//! The frame rate in a small box, while no panel says it (F4, the menu's "FPS at the top"): Darner's (its `overlay/display.rs`).
use std::sync::Arc;

use super::super::Pane;
use super::draw::{Face, Sheet, border, layout_scale, s, scale_for, shadow, text_px, theme};
use super::look;
use crate::settings;

/// As it was painted last: from which text, for which picture, in which corner.
#[derive(Default)]
pub(in super::super) struct Line {
    before: Option<(String, [u32; 2], [bool; 2], Option<u32>, Arc<Pane>)>,
}

/// `frame`: milliseconds; `shown`: pictures a second, if some are generated.
fn said(frame: f32, shown: Option<u32>) -> String {
    let text = larp_core::i18n::text;
    let line = format!("{} {:.1}", text("hud.fps"), 1000.0 / frame.max(0.001));
    shown.map_or(line.clone(), |n| format!("{line}  {} {n}", text("hud.frame_generation")))
}

fn paint(text: &str, pct: u32) -> Result<([u32; 2], Vec<u32>), String> {
    let of = |base| s(base, layout_scale(pct));
    let (room, high, pad, face) = (of(340), of(30), of(10), Face(text_px(14, pct), true));
    let wide = (Sheet::new([room, high])?.width(text, face).max(0) as u32 + 2 * pad).min(room);
    let mut c = Sheet::new([wide, high])?;
    let bar = of(2).max(2);
    c.ground(border(pct), bar);
    let text = c.fitted(text, face, wide.saturating_sub(2 * pad) as i32);
    c.text([pad as i32, (bar + of(5)) as i32], text, face, theme::CYAN, shadow(pct), false);
    Ok(([wide, high], c.texels(1.0)))
}

impl Line {
    /// The box for a picture of this size. None: there is no frame yet, or it cannot be painted.
    pub(in super::super) fn pane(&mut self, frame: Option<f32>, shown: Option<u32>, picture: [u32; 2]) -> Option<Arc<Pane>> {
        let (text, look) = (said(frame?, shown), look::now());
        let corner = look.corner.unwrap_or_else(settings::panel_corner);
        if let Some((said, over, at, large, pane)) = &self.before
            && (said, over, at, large) == (&text, &picture, &corner, &look.percent)
        {
            return Some(pane.clone());
        }
        let pct = look.percent.unwrap_or_else(|| scale_for(picture[1]));
        let (size, texels) = match paint(&text, pct) {
            Ok(painted) => painted,
            Err(why) => {
                tracing::debug!("panels: the frame rate: {why}");
                return None;
            }
        };
        let margin = s(10, layout_scale(pct));
        let at = std::array::from_fn(|i| {
            let free = picture[i].saturating_sub(size[i]);
            if corner[i] { free.saturating_sub(margin) } else { margin.min(free) }
        });
        let pane = Arc::new(Pane { at, size, texels });
        self.before = Some((text, picture, corner, look.percent, pane.clone()));
        Some(pane)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_the_shown_pictures_with_frame_generation() {
        let plain = said(16.9, None);
        assert!(plain.ends_with(" 59.2"), "{plain}");
        let more = said(16.9, Some(118));
        assert!(more.starts_with(&plain) && more.ends_with(" 118"), "{more}");
    }
}
