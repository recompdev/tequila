//! What the panels are drawn with: boxes, and Windows' own letters with a shadow under them, at the sizes and in the colours of Darner's panels
//! (its `overlay/dfont.rs`).
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::*;

use super::super::page::Colour;
use super::super::paint::Canvas;

/// The colours of every box.
pub(super) mod theme {
    use super::Colour;
    pub const BG: Colour = [17, 13, 28];
    pub const BORDER: Colour = [58, 43, 82];
    pub const DIVIDER: Colour = [42, 32, 61];
    pub const GRAPH_BG: Colour = [24, 18, 40];
    /// The bar on top runs from one to the other.
    pub const PINK: Colour = [255, 79, 163];
    pub const CYAN: Colour = [92, 235, 255];
    /// On; changed; too much.
    pub const MINT: Colour = [92, 255, 184];
    pub const AMBER: Colour = [255, 184, 92];
    pub const CORAL: Colour = [255, 110, 140];
    /// A value, the name beside it, and what matters less.
    pub const TEXT: Colour = [232, 226, 244];
    pub const LABEL: Colour = [198, 190, 218];
    pub const MUTED: Colour = [146, 136, 172];
    pub const SHADOW: Colour = [5, 3, 10];
}

/// The scale of a box in percent for a picture so many lines high.
pub(super) fn scale_for(height: u32) -> u32 {
    (height * 117 / 1080).clamp(95, 275)
}

/// `base` texels (at 100 %) at `pct` percent.
pub(super) const fn s(base: u32, pct: u32) -> u32 {
    (base * pct + 50) / 100
}

/// The smallest text that can still be read, and the scale below which the room for a text does not shrink any more.
const SMALLEST: u32 = 8;
const LEAST_LAYOUT: u32 = 73;

pub(super) fn text_px(base: u32, pct: u32) -> u32 {
    s(base, pct).max(SMALLEST)
}

pub(super) fn layout_scale(pct: u32) -> u32 {
    pct.max(LEAST_LAYOUT)
}

/// How thick a line is, and how far a text's shadow lies from it.
pub(super) fn border(pct: u32) -> u32 {
    if pct < 200 { 1 } else { pct / 100 }
}

pub(super) fn shadow(pct: u32) -> i32 {
    if pct < 220 { 1 } else { (pct / 110) as i32 }
}

fn mix(a: Colour, b: Colour, t: f32) -> Colour {
    [0, 1, 2].map(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}

fn texel([r, g, b]: Colour) -> u32 {
    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// How a text looks: its height in texels, and whether it is bold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Face(pub(super) u32, pub(super) bool);

/// A box that is drawn.
pub(super) struct Sheet {
    canvas: Canvas,
    pub(super) size: [u32; 2],
    fonts: Vec<(Face, HFONT)>,
}

impl Sheet {
    pub(super) fn new(size: [u32; 2]) -> Result<Sheet, String> {
        Ok(Sheet { canvas: Canvas::new(size.map(|n| n.max(1) as usize))?, size, fonts: Vec::new() })
    }

    /// From one corner to before the other, as far as it lies in the box.
    pub(super) fn fill(&mut self, [x0, y0]: [u32; 2], [x1, y1]: [u32; 2], colour: Colour) {
        let [w, h] = self.size;
        let (x0, x1, y0, y1) = (x0.min(w) as usize, x1.min(w) as usize, y0.min(h) as usize, y1.min(h) as usize);
        if x0 < x1 && y0 < y1 {
            self.canvas.texels().chunks_exact_mut(w as usize).take(y1).skip(y0).for_each(|row| row[x0..x1].fill(texel(colour)));
        }
    }

    /// Columns that stand on the row before `low`, one beside the other from `x0` to before `x1`: as high as `high` says, none higher than the box.
    /// (Windows is waited for once, and not for each of them as with [`Self::fill`].)
    pub(super) fn columns(&mut self, [x0, x1]: [u32; 2], low: u32, colour: Colour, high: impl Fn(u32) -> u32) {
        let [w, h] = self.size;
        let texels = self.canvas.texels();
        for x in x0..x1.min(w) {
            for y in low.saturating_sub(high(x - x0))..low.min(h) {
                texels[(y * w + x) as usize] = texel(colour);
            }
        }
    }

    /// Only the ground, with the line on either side: what any row between the first and the last lies on.
    pub(super) fn blank(&mut self, line: u32) {
        let row = plain(self.size[0], line);
        self.canvas.texels().chunks_exact_mut(row.len()).for_each(|to| to.copy_from_slice(&row));
    }

    /// Adds the rows from `from` on, as many as `high`, to `out`, as [`Self::texels`] has them. False: something lies above or below them on what was
    /// [`Self::blank`], and they are not all there is.
    pub(super) fn strip(&mut self, from: u32, high: u32, line: u32, ground: f32, out: &mut Vec<u32>) -> bool {
        let (row, w) = (plain(self.size[0], line), self.size[0] as usize);
        let (above, rest) = self.canvas.texels().split_at(from as usize * w);
        let (rows, below) = rest.split_at(high as usize * w);
        out.extend(rows.iter().map(laid(ground)));
        above.chunks_exact(w).chain(below.chunks_exact(w)).all(|of| of.iter().zip(&row).all(|(&t, &p)| t & 0xff_ffff == p))
    }

    /// The box's ground, a line around it, and the coloured bar along its top.
    pub(super) fn ground(&mut self, line: u32, bar: u32) {
        let [w, h] = self.size;
        self.fill([0, 0], [w, h], theme::BORDER);
        self.fill([line, line], [w.saturating_sub(line), h.saturating_sub(line)], theme::BG);
        let across: Vec<u32> = (0..w).map(|x| texel(mix(theme::PINK, theme::CYAN, x as f32 / w.saturating_sub(1).max(1) as f32))).collect();
        self.canvas.texels().chunks_exact_mut(w as usize).take(bar as usize).for_each(|row| row.copy_from_slice(&across));
    }

    /// Runs `with` while the letters of `face` are chosen.
    fn chosen<R>(&mut self, face: Face, with: impl FnOnce(HDC) -> R) -> R {
        let font = match self.fonts.iter().find(|f| f.0 == face) {
            Some(f) => f.1,
            None => {
                let name: Vec<u16> = wide("Consolas\0");
                let weight = if face.1 { FW_BOLD } else { FW_NORMAL } as i32;
                // (A PC without them gives others whose letters are all as wide as each other.)
                let family = u32::from(FIXED_PITCH | FF_MODERN);
                // SAFETY: a plain creation; the name ends with a nought.
                let font = unsafe { CreateFontW(-(face.0 as i32), 0, 0, 0, weight, 0, 0, 0, 0, 0, 0, ANTIALIASED_QUALITY as u32, family, name.as_ptr()) };
                self.fonts.push((face, font));
                font
            }
        };
        let dc = self.canvas.dc();
        // SAFETY: the canvas's own; the letters live as long as the sheet, and are not chosen any more after this.
        unsafe {
            let before = SelectObject(dc, font);
            let done = with(dc);
            SelectObject(dc, before);
            done
        }
    }

    pub(super) fn width(&mut self, text: &str, face: Face) -> i32 {
        let text = wide(text);
        self.chosen(face, |dc| width(dc, &text))
    }

    /// As much of a text from its beginning as fits.
    pub(super) fn fitted<'a>(&mut self, text: &'a str, face: Face, room: i32) -> &'a str {
        let units = wide(text);
        let (mut fits, mut size) = (0, SIZE::default());
        // SAFETY: the text is as long as is said; there is room for the answers.
        self.chosen(face, |dc| unsafe { GetTextExtentExPointW(dc, units.as_ptr(), units.len() as i32, room.max(0), &mut fits, null_mut(), &mut size) });
        let mut left = fits.max(0) as usize;
        let end = text.char_indices().find(|(_, c)| {
            let fits = c.len_utf16() <= left;
            left = left.saturating_sub(c.len_utf16());
            !fits
        });
        &text[..end.map_or(text.len(), |(at, _)| at)]
    }

    /// A text with its upper left corner there, or (`from_right`) its upper right one, over a shadow so far away (0: none).
    pub(super) fn text(&mut self, [x, y]: [i32; 2], text: &str, face: Face, colour: Colour, shadow: i32, from_right: bool) {
        let text = wide(text);
        self.chosen(face, |dc| {
            let x = if from_right { x - width(dc, &text) } else { x };
            let put = |by: i32, [r, g, b]: Colour| {
                // SAFETY: the canvas's own; the text is as long as is said, and Windows draws nothing outside of the canvas.
                unsafe {
                    SetTextColor(dc, u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16);
                    TextOutW(dc, x + by, y + by, text.as_ptr(), text.len() as i32);
                }
            };
            if shadow > 0 {
                put(shadow, theme::SHADOW);
            }
            put(0, colour);
        });
    }

    /// The box as [`super::Pane`] has it: all of it covers, but for its ground, which does so much (0 to 1).
    pub(super) fn texels(&mut self, ground: f32) -> Vec<u32> {
        self.canvas.texels().iter().map(laid(ground)).collect()
    }
}

/// A texel of a canvas as [`Sheet::texels`] has it.
fn laid(ground: f32) -> impl Fn(&u32) -> u32 {
    let covers = (ground.clamp(0.0, 1.0) * 255.0).round() as u32;
    let part = |shift: u32, c: u8| (u32::from(c) * covers + 127) / 255 << shift;
    let [r, g, b] = theme::BG;
    let (plain, laid) = (texel(theme::BG), covers << 24 | part(16, r) | part(8, g) | part(0, b));
    move |&t| if t & 0xff_ffff == plain { laid } else { t | 0xff00_0000 }
}

/// A row of a box with nothing on it.
fn plain(wide: u32, line: u32) -> Vec<u32> {
    (0..wide).map(|x| texel(if x < line || x >= wide.saturating_sub(line) { theme::BORDER } else { theme::BG })).collect()
}

/// How wide a text is in the letters chosen now.
pub(super) fn width(dc: HDC, text: &[u16]) -> i32 {
    let mut size = SIZE::default();
    // SAFETY: the text is as long as is said, and there is room for the answer.
    unsafe { GetTextExtentPoint32W(dc, text.as_ptr(), text.len() as i32, &mut size) };
    size.cx
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: made here, once each, and not chosen any more.
        self.fonts.iter().for_each(|&(_, font)| _ = unsafe { DeleteObject(font) });
    }
}
