//! A page as texels. Windows draws the words (GDI, in the letters of its own windows); the rest is done here.
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::*;

use super::page::{Colour, EDGE, GROUND, How, Mark, Page, Side};

/// How round its corners are, in the height of its text.
const ROUND: f32 = 0.55;

/// Texels with room for words of Windows'.
pub(super) struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    texels: *mut u32,
    size: [usize; 2],
    /// The letters used so far: their height, whether they are bold.
    fonts: Vec<(i32, bool, bool, HFONT)>,
}

impl Canvas {
    pub(super) fn new(size: [usize; 2]) -> Result<Canvas, String> {
        // SAFETY: plain creations; whatever one of them made goes with the canvas.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut canvas = Canvas { dc, bitmap: null_mut(), before: null_mut(), texels: null_mut(), size, fonts: Vec::new() };
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size[0] as i32,
                // (Upside down for Windows: the first row is the top one.)
                biHeight: -(size[1] as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut at = null_mut();
            canvas.bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut at, null_mut(), 0);
            if dc.is_null() || canvas.bitmap.is_null() || at.is_null() {
                return Err(format!("Windows has no room for a panel of {}x{}", size[0], size[1]));
            }
            canvas.texels = at.cast();
            canvas.before = SelectObject(dc, canvas.bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Ok(canvas)
        }
    }

    /// What Windows calls it.
    pub(super) fn dc(&self) -> HDC {
        self.dc
    }

    /// Its texels, once Windows has drawn what it was asked for.
    pub(super) fn texels(&mut self) -> &mut [u32] {
        // SAFETY: the bitmap's own memory, four bytes a texel; nobody else has it.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.texels, self.size[0] * self.size[1])
        }
    }

    /// Fills what of a box lies on the canvas; from one corner to the other.
    fn fill(&mut self, from: [f32; 2], to: [f32; 2], colour: Colour) {
        let size = self.size;
        let span = |i: usize| {
            let n = size[i];
            let [a, b] = [from[i], to[i]].map(|v| v.round().clamp(0.0, n as f32) as usize);
            // (However thin it is, it is seen.)
            (a.min(n.saturating_sub(1)), if b > a { b } else { (a + 1).min(n) })
        };
        let ((left, right), (top, bottom)) = (span(0), span(1));
        for row in self.texels().chunks_exact_mut(size[0]).take(bottom).skip(top) {
            row[left..right].fill(texel(colour));
        }
    }

    fn outline(&mut self, from: [f32; 2], to: [f32; 2], radius: f32, weight: f32, colour: Colour) {
        let [r, g, b] = colour.map(u32::from);
        let [left, top] = from.map(|p| p.round() as i32);
        let [right, bottom] = to.map(|p| p.round() as i32);
        let diameter = (2.0 * radius).round() as i32;
        // SAFETY: the pen and brush are selected only for this call and restored before deleting the pen.
        unsafe {
            let pen = CreatePen(PS_SOLID, (weight.round() as i32).max(1), r | g << 8 | b << 16);
            if pen.is_null() {
                return;
            }
            let previous_pen = SelectObject(self.dc, pen);
            let previous_brush = SelectObject(self.dc, GetStockObject(NULL_BRUSH));
            RoundRect(self.dc, left, top, right, bottom, diameter, diameter);
            SelectObject(self.dc, previous_brush);
            SelectObject(self.dc, previous_pen);
            DeleteObject(pen);
        }
    }

    /// Paints an antialiased shape around its centre. Negative distance is inside.
    fn shape(&mut self, centre: [f32; 2], reach: f32, colour: Colour, distance: impl Fn(f32, f32) -> f32) {
        let [width, height] = self.size;
        let [cx, cy] = centre;
        let span = |c: f32, limit: usize| {
            ((c - reach - 1.0).floor().max(0.0) as usize).min(limit)
                ..((c + reach + 1.0).ceil().max(0.0) as usize).min(limit)
        };
        let columns = span(cx, width);
        let texels = self.texels();
        for y in span(cy, height) {
            for x in columns.clone() {
                let coverage = (0.5 - distance(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy)).clamp(0.0, 1.0);
                let pixel = &mut texels[y * width + x];
                let component = |i: usize, shift: u32| {
                    let old = ((*pixel >> shift) & 255) as f32;
                    (old + (f32::from(colour[i]) - old) * coverage).round() as u8
                };
                *pixel = texel([component(0, 16), component(1, 8), component(2, 0)]);
            }
        }
    }

    fn disc(&mut self, centre: [f32; 2], radius: f32, colour: Colour) {
        self.shape(centre, radius, colour, |x, y| x.hypot(y) - radius);
    }

    fn cross(&mut self, centre: [f32; 2], reach: f32, weight: f32, colour: Colour) {
        let half = weight / 2.0;
        self.shape(centre, reach + half, colour, |x, y| {
            // Fold onto one quadrant, then find the distance to the finite diagonal stroke.
            let (x, y) = (x.abs(), y.abs());
            let closest = ((x + y) / 2.0).min(reach);
            (x - closest).hypot(y - closest) - half
        });
    }

    fn font(&mut self, height: i32, bold: bool, condensed: bool) -> HFONT {
        if let Some(&(.., font)) = self.fonts.iter().find(|f| (f.0, f.1, f.2) == (height, bold, condensed)) {
            return font;
        }
        let name: Vec<u16> = if condensed { "Bahnschrift Condensed\0" } else { "Segoe UI\0" }.encode_utf16().collect();
        let weight = if bold { FW_SEMIBOLD } else { FW_NORMAL } as i32;
        // SAFETY: a plain creation; the name ends with a nought.
        let font = unsafe {
            let (set, precision, clip) = (DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32);
            CreateFontW(-height, 0, 0, 0, weight, 0, 0, 0, set, precision, clip, ANTIALIASED_QUALITY as u32, u32::from(DEFAULT_PITCH), name.as_ptr())
        };
        self.fonts.push((height, bold, condensed, font));
        font
    }

    fn words(&mut self, from: [f32; 2], to: [f32; 2], text: &str, height: f32, how: &How) {
        let wide: Vec<u16> = text.encode_utf16().collect();
        // Windows DrawTextW reads the first UTF-16 unit even when len is 0, and an empty Vec points nowhere.
        if wide.is_empty() {
            return;
        }
        let font = self.font((height.round() as i32).max(1), how.bold, how.condensed);
        let mut room = RECT { left: from[0].round() as i32, top: from[1].round() as i32, right: to[0].round() as i32, bottom: to[1].round() as i32 };
        let side = match how.side {
            Side::Left => DT_LEFT,
            Side::Middle => DT_CENTER,
            Side::Right => DT_RIGHT,
        };
        let lines = if how.wrap { DT_WORDBREAK | DT_EDITCONTROL } else { DT_SINGLELINE | DT_VCENTER };
        let [r, g, b] = how.colour.map(u32::from);
        // SAFETY: the canvas's own; the text is as long as is said.
        unsafe {
            let before = SelectObject(self.dc, font);
            SetTextColor(self.dc, r | g << 8 | b << 16);
            DrawTextW(self.dc, wide.as_ptr(), wide.len() as i32, &mut room, side | lines | DT_NOPREFIX | DT_END_ELLIPSIS);
            SelectObject(self.dc, before);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: what it made, once; nothing of it is chosen any more when it goes.
        unsafe {
            if !self.before.is_null() {
                SelectObject(self.dc, self.before);
            }
            self.fonts.iter().for_each(|&(.., font)| _ = DeleteObject(font));
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            if !self.dc.is_null() {
                DeleteDC(self.dc);
            }
        }
    }
}

fn texel([r, g, b]: Colour) -> u32 {
    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

/// The page with text `em` texels high: its size, and its texels as [`super::Pane`] has them.
pub(super) fn paint(page: &Page, em: f32) -> Result<([u32; 2], Vec<u32>), String> {
    raster(page, em, None)
}

/// A full-width, opaque banner without the floating panels' rounded border.
pub(super) fn banner(page: &Page, em: f32, width: u32) -> Result<([u32; 2], Vec<u32>), String> {
    raster(page, em, Some(width))
}

fn raster(page: &Page, em: f32, banner_width: Option<u32>) -> Result<([u32; 2], Vec<u32>), String> {
    let mut size = page.size.map(|n| (n * em).ceil().clamp(1.0, 8192.0) as usize);
    if let Some(width) = banner_width {
        size[0] = width.clamp(1, 8192) as usize;
    }
    let mut canvas = Canvas::new(size)?;
    canvas.texels().fill(texel(GROUND));
    let px = |at: [f32; 2]| at.map(|n| n * em);
    let far = |at: [f32; 2], size: [f32; 2]| [(at[0] + size[0]) * em, (at[1] + size[1]) * em];
    for mark in &page.marks {
        match *mark {
            Mark::Box { at, size, colour } => canvas.fill(px(at), far(at, size), colour),
            Mark::Outline { at, size, radius, colour } => canvas.outline(px(at), far(at, size), radius * em, 2.0 * em, colour),
            Mark::Disc { centre, radius, colour } => canvas.disc(px(centre), radius * em, colour),
            Mark::Cross { centre, reach, weight, colour } => canvas.cross(px(centre), reach * em, weight * em, colour),
            Mark::Columns { at, size, ref numbers, top, ref lines, colour } => {
                let ([left, up], [right, down]) = (px(at), far(at, size));
                let height = |n: f32| (n / top).clamp(0.0, 1.0) * (down - up);
                let each = (right - left) / numbers.len().max(1) as f32;
                for (i, &n) in numbers.iter().enumerate() {
                    let x = left + each * i as f32;
                    canvas.fill([x, down - height(n)], [x + each, down], colour(n));
                }
                for &n in lines {
                    let y = down - height(n);
                    canvas.fill([left, y], [right, y], super::page::EDGE);
                }
            }
            Mark::Words { .. } => {}
        }
    }
    for mark in &page.marks {
        if let Mark::Words { at, size, text, how } = mark {
            canvas.words(px(*at), far(*at, *size), text, em * how.em, how);
        }
    }
    let [width, height] = size;
    let round = (ROUND * em).min(width.min(height) as f32 / 2.0);
    let mut texels = canvas.texels().to_vec();
    if banner_width.is_some() {
        for t in &mut texels {
            *t |= 0xff00_0000;
        }
    } else {
        for (i, t) in texels.iter_mut().enumerate() {
            *t = laid(*t, inside([i % width, i / width], size, round), page.covers);
        }
    }
    Ok((size.map(|n| n as u32), texels))
}

/// How far inside the panel's edge the middle of a texel lies (below nought: outside), where its corners are as round as this.
fn inside(at: [usize; 2], size: [usize; 2], round: f32) -> f32 {
    let [x, y] = [0, 1].map(|i| {
        let middle = at[i] as f32 + 0.5;
        middle.min(size[i] as f32 - middle)
    });
    if x < round && y < round { round - (round - x).hypot(round - y) } else { x.min(y) }
}

/// A texel of the panel as it lies over the picture: a thin line along the edge, nothing outside.
fn laid(t: u32, inside: f32, covers: f32) -> u32 {
    let there = (inside + 0.5).clamp(0.0, 1.0);
    let line = (1.5 - inside).clamp(0.0, 1.0);
    let covers = covers * there;
    let part = |shift: u32, edge: u8| {
        let c = (t >> shift & 255) as f32;
        ((c + (f32::from(edge) - c) * line) * covers).round() as u32
    };
    let [r, g, b] = EDGE;
    ((covers * 255.0).round() as u32) << 24 | part(16, r) << 16 | part(8, g) << 8 | part(0, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::page::{ACCENT, GOOD, TEXT, WARN};

    #[test]
    fn a_page_becomes_texels_that_lie_over_a_picture() {
        let mut page = Page::wide(20.0);
        page.more(10.0);
        page.fill([1.0, 1.0], [4.0, 2.0], ACCENT);
        page.words([6.0, 1.0], [12.0, 2.0], "Settings", How::of(TEXT).em(1.5).bold());
        page.words([6.0, 5.0], [12.0, 1.0], "in the middle", How::of(TEXT).at(Side::Middle));
        let numbers = vec![1.0, 2.0, 4.0, 40.0];
        page.marks.push(Mark::Columns { at: [1.0, 5.0], size: [4.0, 4.0], numbers, top: 4.0, lines: vec![3.0], colour: |n| if n > 3.0 { WARN } else { GOOD } });
        let ([w, h], texels) = paint(&page, 10.0).unwrap();
        assert_eq!(([w, h], texels.len()), ([200, 100], 20_000));
        let at = |x: usize, y: usize| texels[y * 200 + x];
        let over = |c: Colour| laid(texel(c), 50.0, page.covers);
        assert_eq!(over([255, 255, 255]), 0xf0f0_f0f0, "the colours are multiplied by how much it covers");
        assert_eq!((at(100, 2), at(30, 20), at(9, 20), at(50, 20)), (over(GROUND), over(ACCENT), over(GROUND), over(GROUND)));
        // Columns: a quarter, a half, all, and no higher than all; the line lies over them.
        let column = |x: usize| (50..90).filter(|&y| at(x, y) != over(GROUND) && at(x, y) != over(EDGE)).count();
        assert_eq!([15, 25, 35, 45].map(column), [10, 20, 39, 39]);
        assert_eq!([at(15, 60), at(35, 60)], [over(EDGE); 2]);
        assert_eq!((at(15, 85), at(35, 85), at(45, 55)), (over(GOOD), over(WARN), over(WARN)));
        // The corner is round, with nothing outside and a line along the edge.
        assert_eq!((at(0, 0), at(199, 99)), (0, 0));
        assert_eq!(at(100, 0) >> 24, 240);
        assert_ne!(at(100, 0), at(100, 2));
        // Words are drawn where they are to be, and nowhere else.
        let drawn = |xs: std::ops::Range<usize>, ys: std::ops::Range<usize>| ys.flat_map(|y| xs.clone().map(move |x| (x, y))).filter(|&(x, y)| at(x, y) != over(GROUND)).count();
        assert!(drawn(60..180, 10..30) > 100);
        assert_eq!(drawn(60..180, 32..48), 0);
        let (left, right) = (drawn(60..80, 50..60), drawn(160..180, 50..60));
        assert!(drawn(80..160, 50..60) > 50 && left == 0 && right == 0, "{left} {right}");
    }

    #[test]
    fn a_text_of_no_letters_draws_nothing() {
        let with = |how: Option<How>| {
            let mut page = Page::wide(12.0);
            page.more(4.0);
            how.into_iter().for_each(|how| page.words([1.0, 1.0], [10.0, 2.0], "", how));
            paint(&page, 10.0).unwrap().1
        };
        for how in [How::of(TEXT), How::of(TEXT).wrap()] {
            assert_eq!(with(Some(how)), with(None));
        }
    }

    #[test]
    fn a_long_text_goes_on_in_the_next_line_or_is_cut_off() {
        let text = "a text that is far longer than the room there is for it on this panel";
        let rows = |how: How| {
            let mut page = Page::wide(12.0);
            page.more(8.0);
            page.words([1.0, 1.0], [10.0, 6.0], text, how);
            let ([w, _], texels) = paint(&page, 20.0).unwrap();
            let ground = laid(texel(GROUND), 50.0, page.covers);
            let ink: Vec<_> = texels.chunks(w as usize).map(|row| row[10..row.len() - 10].iter().any(|&t| t != ground)).collect();
            // (The edge above and below is a row of its own.)
            let from = 4;
            ink[from..ink.len() - 4].windows(2).filter(|w| !w[0] && w[1]).count()
        };
        assert_eq!(rows(How::of(TEXT)), 1);
        assert!(rows(How::of(TEXT).wrap()) >= 3);
    }
}
