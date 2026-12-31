//! High-DPI antialiased 2D software canvas and supersampled TrueType text
//! rasterizer for the Tequila F10 In-Game Menu.
//!
//! Draws premultiplied RGBA surfaces using analytical signed-distance-field
//! (SDF) primitives (rounded rectangles, multi-stop gradients, radial ambient
//! glass glows, top-lit specular glass borders, pill switches, tactile sliders,
//! vector chevrons, and the geometric Tequila emblem) paired with 4×
//! supersampled Windows GDI TrueType text (`Segoe UI`, `Bahnschrift SemiBold`,
//! `Consolas`) and a deterministic Scale2x bitmap fallback when GDI is not
//! available.

use super::font;
use super::theme::{GlassTheme, blend};

/// Below this size the wide display face crowds small live numbers, so they
/// use the body numeric face (still with tabular digits).
const SIGN_NUMERIC_MIN_PX: f32 = 20.0;
/// The display face is very wide; set it a little smaller so headings and
/// tabs keep the width the layout was made for.
const SIGN_SIZE_BOOST: f32 = 0.86;

/// Headings and tags use the display face, always in capitals. Body text and
/// numbers keep their case.
fn signage(style: FontStyle, size_px: f32, text: &str) -> (FontStyle, f32, std::borrow::Cow<'_, str>) {
    match style {
        FontStyle::Display | FontStyle::UiBold => {
            let text = if text.chars().any(char::is_lowercase) {
                std::borrow::Cow::Owned(text.to_uppercase())
            } else {
                std::borrow::Cow::Borrowed(text)
            };
            (style, size_px * SIGN_SIZE_BOOST, text)
        }
        FontStyle::Numeric if size_px < SIGN_NUMERIC_MIN_PX => {
            (FontStyle::NumericBody, size_px, std::borrow::Cow::Borrowed(text))
        }
        _ => (style, size_px, std::borrow::Cow::Borrowed(text)),
    }
}

/// Axis-aligned rectangle in logical/device pixels (`x`, `y`, `w`, `h`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Rect {
    #[inline]
    pub(crate) const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[inline]
    pub(crate) fn right(self) -> f32 {
        self.x + self.w
    }

    #[inline]
    pub(crate) fn bottom(self) -> f32 {
        self.y + self.h
    }

    #[inline]
    pub(crate) fn center_y(self) -> f32 {
        self.y + self.h * 0.5
    }

    #[inline]
    pub(crate) fn contains(self, px: f32, py: f32) -> bool {
        self.w > 0.0
            && self.h > 0.0
            && px >= self.x
            && px <= self.right()
            && py >= self.y
            && py <= self.bottom()
    }

    #[inline]
    pub(crate) fn intersect(self, other: Self) -> Self {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        Self {
            x: x0,
            y: y0,
            w: (x1 - x0).max(0.0),
            h: (y1 - y0).max(0.0),
        }
    }
}

/// Typographic role controlling face selection, weight, and tabular digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FontStyle {
    /// Geometric display grotesque for brand wordmark & hero headings.
    Display,
    /// Clean sans-serif for setting labels and body copy.
    Ui,
    /// Semibold UI sans for selected rows, card headers, and buttons.
    UiSemi,
    /// Bold UI sans for active pill tabs and strong emphasis.
    UiBold,
    /// Condensed semibold with tabular numerals for live FPS / ms / VRAM pills.
    Numeric,
    /// Monospace for keycap hints and binding badges.
    Mono,
    /// Small live numbers: body face with tabular digits (chosen by
    /// `signage` for `Numeric` below `SIGN_NUMERIC_MIN_PX`).
    NumericBody,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextAlign {
    Left,
    Center,
    Right,
}

/// Exact analytical signed distance from point `(px, py)` to a rounded box.
/// Negative inside, `0.0` on boundary, positive outside.
#[inline]
pub(crate) fn sdf_rounded_rect(px: f32, py: f32, rect: Rect, radius: f32) -> f32 {
    let hw = rect.w * 0.5;
    let hh = rect.h * 0.5;
    let r = radius.clamp(0.0, hw.min(hh));
    let cx = rect.x + hw;
    let cy = rect.y + hh;
    let dx = (px - cx).abs() - (hw - r);
    let dy = (py - cy).abs() - (hh - r);
    let ox = dx.max(0.0);
    let oy = dy.max(0.0);
    let outside = (ox * ox + oy * oy).sqrt();
    let inside = dx.max(dy).min(0.0);
    outside + inside - r
}

/// Analytical signed distance from point `(px, py)` to line segment `(x0, y0)-(x1, y1)`.
#[inline]
fn sdf_segment(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let vx = x1 - x0;
    let vy = y1 - y0;
    let wx = px - x0;
    let wy = py - y0;
    let len_sq = vx * vx + vy * vy;
    let t = if len_sq > 1e-6 {
        ((wx * vx + wy * vy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = wx - vx * t;
    let dy = wy - vy * t;
    (dx * dx + dy * dy).sqrt()
}

#[inline]
fn lerp_rgba(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    [
        (f32::from(a[0]) + (f32::from(b[0]) - f32::from(a[0])) * t).round() as u8,
        (f32::from(a[1]) + (f32::from(b[1]) - f32::from(a[1])) * t).round() as u8,
        (f32::from(a[2]) + (f32::from(b[2]) - f32::from(a[2])) * t).round() as u8,
        (f32::from(a[3]) + (f32::from(b[3]) - f32::from(a[3])) * t).round() as u8,
    ]
}

fn sample_stops(stops: &[(f32, [u8; 4])], t: f32) -> [u8; 4] {
    if stops.is_empty() {
        return [0, 0, 0, 0];
    }
    let t = t.clamp(0.0, 1.0);
    if t <= stops[0].0 {
        return stops[0].1;
    }
    for pair in stops.windows(2) {
        let (t0, c0) = pair[0];
        let (t1, c1) = pair[1];
        if t <= t1 {
            let span = (t1 - t0).max(1e-6);
            return lerp_rgba(c0, c1, (t - t0) / span);
        }
    }
    stops[stops.len() - 1].1
}

/// Premultiplied RGBA software canvas with clip stack and SDF primitives.
#[derive(Clone)]
pub(crate) struct Canvas {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Premultiplied RGBA pixels (`width * height`).
    pub(crate) pixels: Vec<[u8; 4]>,
    clips: Vec<Rect>,
}

impl Canvas {
    /// Creates a fully transparent canvas of `width` x `height` pixels.
    pub(crate) fn new(width: u32, height: u32) -> Self {
        let count = (width as usize).saturating_mul(height as usize);
        let full = Rect::new(0.0, 0.0, width as f32, height as f32);
        Self {
            width,
            height,
            pixels: vec![[0, 0, 0, 0]; count],
            clips: vec![full],
        }
    }

    #[inline]
    pub(crate) fn clip_rect(&self) -> Rect {
        self.clips
            .last()
            .copied()
            .unwrap_or_else(|| Rect::new(0.0, 0.0, self.width as f32, self.height as f32))
    }

    pub(crate) fn push_clip(&mut self, rect: Rect) {
        let next = self.clip_rect().intersect(rect);
        self.clips.push(next);
    }

    pub(crate) fn pop_clip(&mut self) {
        if self.clips.len() > 1 {
            self.clips.pop();
        }
    }

    /// Integer pixel bounds `[x0, y0, x1, y1)` clipped to the active clip rect and canvas.
    #[inline]
    fn pixel_bounds(&self, rect: Rect, pad: f32) -> Option<(u32, u32, u32, u32)> {
        if !rect.x.is_finite() || !rect.y.is_finite() || !rect.w.is_finite() || !rect.h.is_finite() {
            return None;
        }
        let expanded = Rect::new(
            rect.x - pad,
            rect.y - pad,
            rect.w + 2.0 * pad,
            rect.h + 2.0 * pad,
        );
        let clipped = expanded.intersect(self.clip_rect());
        if clipped.w <= 0.0 || clipped.h <= 0.0 {
            return None;
        }
        let x0 = (clipped.x.floor().max(0.0) as u32).min(self.width);
        let y0 = (clipped.y.floor().max(0.0) as u32).min(self.height);
        let x1 = (clipped.right().ceil().max(0.0) as u32).min(self.width);
        let y1 = (clipped.bottom().ceil().max(0.0) as u32).min(self.height);
        (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
    }

    /// Porter-Duff source-over of straight RGB `rgb` with effective opacity `alpha` in `[0, 1]`.
    #[inline]
    pub(crate) fn blend_pixel(&mut self, x: u32, y: u32, [r, g, b]: [u8; 3], alpha: f32) {
        if x >= self.width || y >= self.height || alpha <= 0.0 {
            return;
        }
        let a = alpha.min(1.0);
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        if a >= 0.998 {
            self.pixels[idx] = [r, g, b, 255];
            return;
        }
        let dst = self.pixels[idx];
        let inv = 1.0 - a;
        self.pixels[idx] = [
            (f32::from(r) * a + f32::from(dst[0]) * inv).round().min(255.0) as u8,
            (f32::from(g) * a + f32::from(dst[1]) * inv).round().min(255.0) as u8,
            (f32::from(b) * a + f32::from(dst[2]) * inv).round().min(255.0) as u8,
            (255.0 * a + f32::from(dst[3]) * inv).round().min(255.0) as u8,
        ];
    }

    /// Converts premultiplied RGBA pixels into straight-alpha RGBA for D3D12
    /// `SRC_ALPHA / INV_SRC_ALPHA` hardware blending.
    pub(crate) fn to_straight_rgba(&self) -> Vec<[u8; 4]> {
        self.pixels
            .iter()
            .map(|&[r, g, b, a]| {
                if a == 0 {
                    [0, 0, 0, 0]
                } else if a == 255 {
                    [r, g, b, 255]
                } else {
                    let un = |c: u8| {
                        ((u32::from(c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8
                    };
                    [un(r), un(g), un(b), a]
                }
            })
            .collect()
    }

    /// Composites this premultiplied canvas onto a flat RGB background.
    pub(crate) fn composite_over_rgb(&self, bg: [u8; 3]) -> Vec<[u8; 3]> {
        self.pixels
            .iter()
            .map(|&[r, g, b, a]| {
                if a == 255 {
                    [r, g, b]
                } else if a == 0 {
                    bg
                } else {
                    let inv = 1.0 - f32::from(a) / 255.0;
                    [
                        (f32::from(r) + f32::from(bg[0]) * inv).round().min(255.0) as u8,
                        (f32::from(g) + f32::from(bg[1]) * inv).round().min(255.0) as u8,
                        (f32::from(b) + f32::from(bg[2]) * inv).round().min(255.0) as u8,
                    ]
                }
            })
            .collect()
    }

    /// Composites this premultiplied canvas onto another canvas at `(dst_x, dst_y)`.
    #[cfg(test)]
    pub(crate) fn composite_onto(&self, dst: &mut Canvas, dst_x: i32, dst_y: i32) {
        for sy in 0..self.height {
            let dy = dst_y + sy as i32;
            if dy < 0 || dy >= dst.height as i32 {
                continue;
            }
            for sx in 0..self.width {
                let dx = dst_x + sx as i32;
                if dx < 0 || dx >= dst.width as i32 {
                    continue;
                }
                let src = self.pixels[(sy * self.width + sx) as usize];
                if src[3] == 0 {
                    continue;
                }
                let di = (dy as u32 * dst.width + dx as u32) as usize;
                if src[3] == 255 {
                    dst.pixels[di] = src;
                    continue;
                }
                let inv = 1.0 - f32::from(src[3]) / 255.0;
                let d = dst.pixels[di];
                dst.pixels[di] = [
                    (f32::from(src[0]) + f32::from(d[0]) * inv).round().min(255.0) as u8,
                    (f32::from(src[1]) + f32::from(d[1]) * inv).round().min(255.0) as u8,
                    (f32::from(src[2]) + f32::from(d[2]) * inv).round().min(255.0) as u8,
                    (f32::from(src[3]) + f32::from(d[3]) * inv).round().min(255.0) as u8,
                ];
            }
        }
    }

    /// Soft analytical SDF drop shadow around a rounded rectangle.
    pub(crate) fn drop_shadow_rounded_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        spread: f32,
        offset_y: f32,
        color: [u8; 3],
        max_alpha: f32,
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || spread <= 0.0 || max_alpha <= 0.0 {
            return;
        }
        let shifted = Rect::new(rect.x, rect.y + offset_y, rect.w, rect.h);
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(shifted, spread + 1.0) else {
            return;
        };
        let inv_spread = 1.0 / spread;
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = sdf_rounded_rect(px, py, shifted, radius);
                if d >= spread {
                    continue;
                }
                // Inside the panel we still lay down base shadow so translucent glass
                // dims the live scene softly beneath it; outside falls off quadratically.
                let falloff = if d <= 0.0 {
                    1.0
                } else {
                    let u = 1.0 - (d * inv_spread).clamp(0.0, 1.0);
                    u * u * u
                };
                let alpha = max_alpha * falloff;
                if alpha > 0.002 {
                    self.blend_pixel(x, y, color, alpha);
                }
            }
        }
    }

    /// Antialiased solid rounded rectangle.
    pub(crate) fn fill_rounded_rect(&mut self, rect: Rect, radius: f32, color: [u8; 4]) {
        if rect.w <= 0.0 || rect.h <= 0.0 || color[3] == 0 {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, 1.0) else {
            return;
        };
        let base_a = f32::from(color[3]) / 255.0;
        let rgb = [color[0], color[1], color[2]];
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let cov = (0.5 - sdf_rounded_rect(px, py, rect, radius)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, rgb, base_a * cov);
                }
            }
        }
    }

    /// Antialiased rounded rectangle with vertical linear gradient.
    pub(crate) fn fill_rounded_rect_grad_v(
        &mut self,
        rect: Rect,
        radius: f32,
        top: [u8; 4],
        bottom: [u8; 4],
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || (top[3] == 0 && bottom[3] == 0) {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, 1.0) else {
            return;
        };
        let inv_h = 1.0 / rect.h.max(1.0);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let ty = ((py - rect.y) * inv_h).clamp(0.0, 1.0);
            let c = lerp_rgba(top, bottom, ty);
            if c[3] == 0 {
                continue;
            }
            let base_a = f32::from(c[3]) / 255.0;
            let rgb = [c[0], c[1], c[2]];
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let cov = (0.5 - sdf_rounded_rect(px, py, rect, radius)).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, rgb, base_a * cov);
                }
            }
        }
    }

    /// Antialiased rounded rectangle with horizontal linear gradient.
    pub(crate) fn fill_rounded_rect_grad_h(
        &mut self,
        rect: Rect,
        radius: f32,
        left: [u8; 4],
        right: [u8; 4],
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || (left[3] == 0 && right[3] == 0) {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, 1.0) else {
            return;
        };
        let inv_w = 1.0 / rect.w.max(1.0);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let cov = (0.5 - sdf_rounded_rect(px, py, rect, radius)).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let tx = ((px - rect.x) * inv_w).clamp(0.0, 1.0);
                let c = lerp_rgba(left, right, tx);
                if c[3] > 0 {
                    self.blend_pixel(x, y, [c[0], c[1], c[2]], (f32::from(c[3]) / 255.0) * cov);
                }
            }
        }
    }

    /// Antialiased rounded rectangle with 135-degree diagonal gradient (`--album-grad`).
    #[allow(dead_code)]
    pub(crate) fn fill_rounded_rect_grad_diag(
        &mut self,
        rect: Rect,
        radius: f32,
        start: [u8; 4],
        end: [u8; 4],
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || (start[3] == 0 && end[3] == 0) {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, 1.0) else {
            return;
        };
        let inv_w = 1.0 / rect.w.max(1.0);
        let inv_h = 1.0 / rect.h.max(1.0);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let ty = ((py - rect.y) * inv_h).clamp(0.0, 1.0);
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let cov = (0.5 - sdf_rounded_rect(px, py, rect, radius)).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let tx = ((px - rect.x) * inv_w).clamp(0.0, 1.0);
                let t = (tx * 0.72 + ty * 0.28).clamp(0.0, 1.0);
                let c = lerp_rgba(start, end, t);
                if c[3] > 0 {
                    self.blend_pixel(x, y, [c[0], c[1], c[2]], (f32::from(c[3]) / 255.0) * cov);
                }
            }
        }
    }

    /// Multi-stop horizontal gradient clipped to a rounded rectangle (used for
    /// Tequila's signature top Sunset Horizon Beam).
    pub(crate) fn fill_rounded_rect_stops_h(
        &mut self,
        rect: Rect,
        radius: f32,
        stops: &[(f32, [u8; 4])],
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || stops.is_empty() {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, 1.0) else {
            return;
        };
        let inv_w = 1.0 / rect.w.max(1.0);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let cov = (0.5 - sdf_rounded_rect(px, py, rect, radius)).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let tx = ((px - rect.x) * inv_w).clamp(0.0, 1.0);
                let c = sample_stops(stops, tx);
                if c[3] > 0 {
                    self.blend_pixel(x, y, [c[0], c[1], c[2]], (f32::from(c[3]) / 255.0) * cov);
                }
            }
        }
    }

    /// Multi-stop gradient along a CSS-style angle (`deg`, 180 = top to
    /// bottom, 90 = left to right), like `linear-gradient(165deg, ...)`.
    pub(crate) fn fill_rounded_rect_stops_angle(
        &mut self,
        rect: Rect,
        radius: f32,
        deg: f32,
        stops: &[(f32, [u8; 4])],
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || stops.is_empty() {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, 1.0) else {
            return;
        };
        let (dx, dy) = (deg.to_radians().sin(), -deg.to_radians().cos());
        // CSS gradient line: long enough that the corners land on 0 and 1.
        let half = (rect.w * dx.abs() + rect.h * dy.abs()) * 0.5;
        let (cx, cy) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        let inv = 1.0 / (2.0 * half).max(1.0);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let cov = (0.5 - sdf_rounded_rect(px, py, rect, radius)).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let t = (((px - cx) * dx + (py - cy) * dy + half) * inv).clamp(0.0, 1.0);
                let c = sample_stops(stops, t);
                if c[3] > 0 {
                    self.blend_pixel(x, y, [c[0], c[1], c[2]], (f32::from(c[3]) / 255.0) * cov);
                }
            }
        }
    }

    /// Elliptical ambient radial glow clipped cleanly inside `clip_rect` with `clip_radius`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn fill_radial_glow(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        color: [u8; 4],
        clip_rect: Rect,
        clip_radius: f32,
    ) {
        if rx <= 0.0 || ry <= 0.0 || color[3] == 0 {
            return;
        }
        let glow_bounds = Rect::new(cx - rx, cy - ry, rx * 2.0, ry * 2.0).intersect(clip_rect);
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(glow_bounds, 1.0) else {
            return;
        };
        let inv_rx = 1.0 / rx;
        let inv_ry = 1.0 / ry;
        let base_a = f32::from(color[3]) / 255.0;
        let rgb = [color[0], color[1], color[2]];
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let dy = (py - cy) * inv_ry;
            let dy2 = dy * dy;
            if dy2 >= 1.0 {
                continue;
            }
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let dx = (px - cx) * inv_rx;
                let r2 = dx * dx + dy2;
                if r2 >= 1.0 {
                    continue;
                }
                let cov = (0.5 - sdf_rounded_rect(px, py, clip_rect, clip_radius)).clamp(0.0, 1.0);
                if cov <= 0.0 {
                    continue;
                }
                let falloff = (1.0 - r2).powi(2);
                self.blend_pixel(x, y, rgb, base_a * falloff * cov);
            }
        }
    }

    /// Antialiased stroke around a rounded rectangle.
    pub(crate) fn stroke_rounded_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        thickness: f32,
        color: [u8; 4],
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || thickness <= 0.0 || color[3] == 0 {
            return;
        }
        let half = thickness * 0.5;
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, half + 1.0) else {
            return;
        };
        let base_a = f32::from(color[3]) / 255.0;
        let rgb = [color[0], color[1], color[2]];
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = sdf_rounded_rect(px, py, rect, radius);
                let cov = (half + 0.5 - d.abs()).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, rgb, base_a * cov);
                }
            }
        }
    }

    /// Realistic glassmorphism border: crisp 1px rim around all edges with an
    /// elevated top specular sheen along the top curve and edge.
    #[allow(dead_code)]
    pub(crate) fn stroke_glass_rect(
        &mut self,
        rect: Rect,
        radius: f32,
        thickness: f32,
        border: [u8; 4],
        top_sheen: [u8; 4],
    ) {
        if rect.w <= 0.0 || rect.h <= 0.0 || thickness <= 0.0 {
            return;
        }
        let half = thickness * 0.5;
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, half + 1.0) else {
            return;
        };
        let inv_h = 1.0 / rect.h.max(1.0);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let ty = ((py - rect.y) * inv_h).clamp(0.0, 1.0);
            // Specular highlight is strongest across the top 16% of the card.
            let sheen_t = (1.0 - ty / 0.16).clamp(0.0, 1.0);
            let sheen_t = sheen_t * sheen_t;
            let c = lerp_rgba(border, top_sheen, sheen_t);
            if c[3] == 0 {
                continue;
            }
            let base_a = f32::from(c[3]) / 255.0;
            let rgb = [c[0], c[1], c[2]];
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let d = sdf_rounded_rect(px, py, rect, radius);
                let cov = (half + 0.5 - d.abs()).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, rgb, base_a * cov);
                }
            }
        }
    }

    /// Antialiased horizontal hairline divider.
    pub(crate) fn fill_hline(&mut self, x: f32, y: f32, w: f32, thickness: f32, color: [u8; 4]) {
        self.fill_rounded_rect(Rect::new(x, y, w, thickness.max(1.0)), 0.0, color);
    }

    /// Antialiased filled circle.
    pub(crate) fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
        if radius <= 0.0 || color[3] == 0 {
            return;
        }
        let bounds = Rect::new(cx - radius, cy - radius, radius * 2.0, radius * 2.0);
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(bounds, 1.0) else {
            return;
        };
        let base_a = f32::from(color[3]) / 255.0;
        let rgb = [color[0], color[1], color[2]];
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let dy = py - cy;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let dx = px - cx;
                let dist = (dx * dx + dy * dy).sqrt() - radius;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, rgb, base_a * cov);
                }
            }
        }
    }

    /// Antialiased circle outline.
    pub(crate) fn stroke_circle(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        thickness: f32,
        color: [u8; 4],
    ) {
        if radius <= 0.0 || thickness <= 0.0 || color[3] == 0 {
            return;
        }
        let half = thickness * 0.5;
        let bounds = Rect::new(
            cx - radius - half,
            cy - radius - half,
            (radius + half) * 2.0,
            (radius + half) * 2.0,
        );
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(bounds, 1.0) else {
            return;
        };
        let base_a = f32::from(color[3]) / 255.0;
        let rgb = [color[0], color[1], color[2]];
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let dy = py - cy;
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let dx = px - cx;
                let dist = ((dx * dx + dy * dy).sqrt() - radius).abs();
                let cov = (half + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, rgb, base_a * cov);
                }
            }
        }
    }

    /// Analytical antialiased line segment (rounded capsule caps).
    pub(crate) fn fill_line_aa(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        thickness: f32,
        color: [u8; 4],
    ) {
        if thickness <= 0.0 || color[3] == 0 {
            return;
        }
        let half = thickness * 0.5;
        let bounds = Rect::new(
            x0.min(x1) - half,
            y0.min(y1) - half,
            (x0 - x1).abs() + thickness,
            (y0 - y1).abs() + thickness,
        );
        let Some((bx0, by0, bx1, by1)) = self.pixel_bounds(bounds, 1.0) else {
            return;
        };
        let base_a = f32::from(color[3]) / 255.0;
        let rgb = [color[0], color[1], color[2]];
        for y in by0..by1 {
            let py = y as f32 + 0.5;
            for x in bx0..bx1 {
                let px = x as f32 + 0.5;
                let dist = sdf_segment(px, py, x0, y0, x1, y1) - half;
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.0 {
                    self.blend_pixel(x, y, rgb, base_a * cov);
                }
            }
        }
    }

    /// Vector chevron pointing left (`right == false`) or right (`right == true`).
    pub(crate) fn draw_chevron(
        &mut self,
        cx: f32,
        cy: f32,
        size: f32,
        right: bool,
        thickness: f32,
        color: [u8; 4],
    ) {
        let dx = size * 0.34 * if right { 1.0 } else { -1.0 };
        let dy = size * 0.44;
        self.fill_line_aa(cx - dx, cy - dy, cx + dx, cy, thickness, color);
        self.fill_line_aa(cx + dx, cy, cx - dx, cy + dy, thickness, color);
    }

    /// Bilinearly-filtered (2×2 supersampled when downscaling) Porter-Duff
    /// source-over blit of a premultiplied RGBA sprite into `rect`.
    pub(crate) fn draw_premul_rgba_bilinear(
        &mut self,
        rect: Rect,
        src_w: u32,
        src_h: u32,
        src: &[[u8; 4]],
    ) {
        if src_w == 0
            || src_h == 0
            || src.len() < (src_w as usize).saturating_mul(src_h as usize)
            || rect.w <= 0.0
            || rect.h <= 0.0
        {
            return;
        }
        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, 0.0) else {
            return;
        };

        let sw = src_w as f32;
        let sh = src_h as f32;
        let max_sx = (src_w - 1) as i32;
        let max_sy = (src_h - 1) as i32;
        let sw_usize = src_w as usize;

        let sample = |u: f32, v: f32| -> [f32; 4] {
            let fx = (u * sw - 0.5).clamp(0.0, max_sx as f32);
            let fy = (v * sh - 0.5).clamp(0.0, max_sy as f32);
            let ix0 = fx.floor() as i32;
            let iy0 = fy.floor() as i32;
            let ix1 = (ix0 + 1).min(max_sx);
            let iy1 = (iy0 + 1).min(max_sy);
            let tx = fx - ix0 as f32;
            let ty = fy - iy0 as f32;
            let w00 = (1.0 - tx) * (1.0 - ty);
            let w10 = tx * (1.0 - ty);
            let w01 = (1.0 - tx) * ty;
            let w11 = tx * ty;
            let p00 = src[iy0 as usize * sw_usize + ix0 as usize];
            let p10 = src[iy0 as usize * sw_usize + ix1 as usize];
            let p01 = src[iy1 as usize * sw_usize + ix0 as usize];
            let p11 = src[iy1 as usize * sw_usize + ix1 as usize];
            [
                f32::from(p00[0]) * w00
                    + f32::from(p10[0]) * w10
                    + f32::from(p01[0]) * w01
                    + f32::from(p11[0]) * w11,
                f32::from(p00[1]) * w00
                    + f32::from(p10[1]) * w10
                    + f32::from(p01[1]) * w01
                    + f32::from(p11[1]) * w11,
                f32::from(p00[2]) * w00
                    + f32::from(p10[2]) * w10
                    + f32::from(p01[2]) * w01
                    + f32::from(p11[2]) * w11,
                f32::from(p00[3]) * w00
                    + f32::from(p10[3]) * w10
                    + f32::from(p01[3]) * w01
                    + f32::from(p11[3]) * w11,
            ]
        };

        // 2×2 box supersampling when downscaling > 1.5× keeps chrome outlines & sparkles silky.
        let supersample = (sw / rect.w) > 1.5 || (sh / rect.h) > 1.5;
        let inv_w = 1.0 / rect.w;
        let inv_h = 1.0 / rect.h;

        for y in y0..y1 {
            let py = y as f32 + 0.5;
            if py < rect.y || py > rect.bottom() {
                continue;
            }
            let row = (y as usize) * (self.width as usize);
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                if px < rect.x || px > rect.right() {
                    continue;
                }
                let s_px = if supersample {
                    let du = 0.25 * inv_w;
                    let dv = 0.25 * inv_h;
                    let u = (px - rect.x) * inv_w;
                    let v = (py - rect.y) * inv_h;
                    let a = sample((u - du).clamp(0.0, 1.0), (v - dv).clamp(0.0, 1.0));
                    let b = sample((u + du).clamp(0.0, 1.0), (v - dv).clamp(0.0, 1.0));
                    let c = sample((u - du).clamp(0.0, 1.0), (v + dv).clamp(0.0, 1.0));
                    let d = sample((u + du).clamp(0.0, 1.0), (v + dv).clamp(0.0, 1.0));
                    [
                        (a[0] + b[0] + c[0] + d[0]) * 0.25,
                        (a[1] + b[1] + c[1] + d[1]) * 0.25,
                        (a[2] + b[2] + c[2] + d[2]) * 0.25,
                        (a[3] + b[3] + c[3] + d[3]) * 0.25,
                    ]
                } else {
                    sample((px - rect.x) * inv_w, (py - rect.y) * inv_h)
                };
                if s_px[3] <= 0.5 {
                    continue;
                }
                let sa = (s_px[3] / 255.0).clamp(0.0, 1.0);
                let inv = 1.0 - sa;
                let dst = self.pixels[row + x as usize];
                self.pixels[row + x as usize] = [
                    (s_px[0] + f32::from(dst[0]) * inv).round().clamp(0.0, 255.0) as u8,
                    (s_px[1] + f32::from(dst[1]) * inv).round().clamp(0.0, 255.0) as u8,
                    (s_px[2] + f32::from(dst[2]) * inv).round().clamp(0.0, 255.0) as u8,
                    (s_px[3] + f32::from(dst[3]) * inv).round().clamp(0.0, 255.0) as u8,
                ];
            }
        }
    }

    /// Original Tequila geometric sunset emblem (rounded square badge with
    /// glowing sunset sun disc sliced by crisp horizon bands).
    #[cfg(test)]
    pub(crate) fn draw_tequila_emblem(&mut self, rect: Rect, theme: &GlassTheme) {
        let r = rect.h * 0.28;
        // Sunset diagonal gradient badge
        self.fill_rounded_rect_grad_diag(
            rect,
            r,
            [
                theme.active_tab_start[0],
                theme.active_tab_start[1],
                theme.active_tab_start[2],
                255,
            ],
            [
                theme.active_tab_end[0],
                theme.active_tab_end[1],
                theme.active_tab_end[2],
                255,
            ],
        );
        self.stroke_glass_rect(
            rect,
            r,
            1.0,
            [255, 255, 255, 58],
            [255, 255, 255, 130],
        );
        // Sun disc in upper-center of the badge
        let cx = rect.x + rect.w * 0.5;
        let cy = rect.y + rect.h * 0.48;
        let sun_r = rect.h * 0.27;
        // Clip sun disc to top half & draw stylized horizon bars below
        self.push_clip(Rect::new(rect.x, rect.y, rect.w, rect.h * 0.57));
        self.fill_circle(
            cx,
            cy,
            sun_r,
            [theme.accent_warm[0], theme.accent_warm[1], theme.accent_warm[2], 245],
        );
        self.fill_circle(cx, cy - sun_r * 0.22, sun_r * 0.62, [255, 255, 255, 165]);
        self.pop_clip();

        // Three crisp horizon shimmer bars beneath the sun
        let bar_h = (rect.h * 0.065).max(1.2);
        for (i, (y_frac, w_frac, alpha)) in [
            (0.62f32, 0.58f32, 235u8),
            (0.73, 0.44, 195),
            (0.83, 0.28, 150),
        ]
        .into_iter()
        .enumerate()
        {
            let bw = rect.w * w_frac;
            let bx = cx - bw * 0.5;
            let by = rect.y + rect.h * y_frac;
            let c = if i == 0 {
                [255, 255, 255, alpha]
            } else {
                [theme.accent_warm[0], theme.accent_warm[1], theme.accent_warm[2], alpha]
            };
            self.fill_rounded_rect(Rect::new(bx, by, bw, bar_h), bar_h * 0.5, c);
        }
    }

    /// Antialiased pill toggle switch (`on` / `off`).
    pub(crate) fn draw_pill_switch(
        &mut self,
        rect: Rect,
        on: bool,
        focused: bool,
        theme: &GlassTheme,
    ) {
        let r = rect.h * 0.5;
        if on {
            self.fill_rounded_rect_grad_h(
                rect,
                r,
                [
                    theme.toggle_on_start[0],
                    theme.toggle_on_start[1],
                    theme.toggle_on_start[2],
                    245,
                ],
                [
                    theme.toggle_on_end[0],
                    theme.toggle_on_end[1],
                    theme.toggle_on_end[2],
                    245,
                ],
            );
            let border = if focused { [255, 255, 255, 170] } else { [255, 255, 255, 80] };
            self.stroke_rounded_rect(rect, r, 1.0, border);
        } else {
            self.fill_rounded_rect(rect, r, theme.toggle_off_bg);
            let border = if focused { theme.border_focus } else { theme.border_card };
            self.stroke_rounded_rect(rect, r, 1.0, border);
        }
        let pad = (rect.h * 0.14).max(2.0);
        let knob_r = (rect.h * 0.5 - pad).max(2.0);
        let knob_x = if on {
            rect.right() - pad - knob_r
        } else {
            rect.x + pad + knob_r
        };
        let knob_y = rect.center_y();
        // Soft shadow behind thumb
        self.fill_circle(knob_x, knob_y + 1.0, knob_r + 0.8, [0, 0, 0, 68]);
        let thumb_rgb = if on {
            theme.toggle_thumb
        } else {
            blend(theme.palette.fg_muted, theme.palette.fg, if focused { 0.7 } else { 0.35 })
        };
        self.fill_circle(knob_x, knob_y, knob_r, [thumb_rgb[0], thumb_rgb[1], thumb_rgb[2], 255]);
    }

    /// Tactile rounded slider track with gradient progress fill and glowing thumb.
    pub(crate) fn draw_slider(
        &mut self,
        track: Rect,
        fraction: f32,
        focused: bool,
        theme: &GlassTheme,
    ) {
        let frac = fraction.clamp(0.0, 1.0);
        let r = track.h * 0.5;
        // Recessed track
        self.fill_rounded_rect(track, r, theme.slider_track);
        // Active gradient fill
        let fill_w = (track.w * frac).max(if frac > 0.0 { track.h } else { 0.0 });
        if fill_w > 0.5 {
            self.fill_rounded_rect_grad_h(
                Rect::new(track.x, track.y, fill_w.min(track.w), track.h),
                r,
                [
                    theme.slider_fill_start[0],
                    theme.slider_fill_start[1],
                    theme.slider_fill_start[2],
                    255,
                ],
                [
                    theme.slider_fill_end[0],
                    theme.slider_fill_end[1],
                    theme.slider_fill_end[2],
                    255,
                ],
            );
        }
        // Thumb
        let tx = track.x + track.w * frac;
        let ty = track.center_y();
        let thumb_r = (track.h * 1.15).max(5.5);
        if focused {
            self.fill_circle(
                tx,
                ty,
                thumb_r * 1.65,
                [
                    theme.accent_primary[0],
                    theme.accent_primary[1],
                    theme.accent_primary[2],
                    76,
                ],
            );
        }
        self.fill_circle(tx, ty + 1.0, thumb_r + 0.8, [0, 0, 0, 90]);
        self.fill_circle(tx, ty, thumb_r, [255, 255, 255, 255]);
        let ring = if focused {
            [
                theme.accent_primary[0],
                theme.accent_primary[1],
                theme.accent_primary[2],
                240,
            ]
        } else {
            theme.border_focus
        };
        self.stroke_circle(tx, ty, thumb_r - 0.5, 1.5, ring);
    }

    /// Compact inline progress bar (used for VRAM utilization meter).
    pub(crate) fn draw_progress_bar(
        &mut self,
        rect: Rect,
        fraction: f32,
        start_rgb: [u8; 3],
        end_rgb: [u8; 3],
        track_bg: [u8; 4],
    ) {
        let r = rect.h * 0.5;
        self.fill_rounded_rect(rect, r, track_bg);
        let f = fraction.clamp(0.0, 1.0);
        let fill_w = (rect.w * f).min(rect.w);
        if fill_w > 0.5 {
            self.fill_rounded_rect_grad_h(
                Rect::new(rect.x, rect.y, fill_w.max(r.min(rect.w)), rect.h),
                r,
                [start_rgb[0], start_rgb[1], start_rgb[2], 245],
                [end_rgb[0], end_rgb[1], end_rgb[2], 245],
            );
        }
    }

    /// Sleek pill-rounded segmented utilization bar (e.g. VRAM pools) with subtle
    /// top specular sheen and optional vertical threshold markers (`target` / `budget`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_segmented_bar(
        &mut self,
        rect: Rect,
        segments: &[(f32, [u8; 3])],
        track_bg: [u8; 4],
        border: [u8; 4],
        target_mark: Option<(f32, [u8; 4])>,
        budget_mark: Option<(f32, [u8; 4])>,
    ) {
        if rect.w <= 1.0 || rect.h <= 1.0 {
            return;
        }
        let r = (rect.h * 0.5).min(rect.w * 0.5);
        self.fill_rounded_rect(rect, r, track_bg);

        if !segments.is_empty()
            && let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, 1.0)
        {
            // Precompute cumulative segment boundaries in canvas X pixels.
            let mut spans: Vec<(f32, f32, [u8; 3])> = Vec::with_capacity(segments.len());
            let mut cursor = rect.x;
            let right_edge = rect.right();
            for &(frac, rgb) in segments {
                let w = (frac.max(0.0) * rect.w).min(right_edge - cursor);
                if w >= 0.4 {
                    spans.push((cursor, cursor + w, rgb));
                    cursor += w;
                }
                if cursor >= right_edge - 0.1 {
                    break;
                }
            }

            let inv_h = 1.0 / rect.h.max(1.0);
            for y in y0..y1 {
                let py = y as f32 + 0.5;
                let ty = ((py - rect.y) * inv_h).clamp(0.0, 1.0);
                // Soft top specular highlight + grounded bottom shade for glass bar depth.
                let sheen = ((1.0 - ty / 0.48).clamp(0.0, 1.0)).powi(2) * 0.18;
                let mut seg_idx = 0usize;
                for x in x0..x1 {
                    let px = x as f32 + 0.5;
                    while seg_idx < spans.len() && px >= spans[seg_idx].1 {
                        seg_idx += 1;
                    }
                    if seg_idx >= spans.len() {
                        break;
                    }
                    let (sx0, sx1, base_rgb) = spans[seg_idx];
                    if px < sx0 {
                        continue;
                    }
                    let cov = (0.5 - sdf_rounded_rect(px, py, rect, r)).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    // Subtle 0.8px soft divider between adjacent segments wider than 4px.
                    let seam_dim = if seg_idx > 0 && (sx1 - sx0) > 4.0 && (px - sx0) < 0.85 {
                        0.72
                    } else {
                        1.0
                    };
                    let lit = if sheen > 0.001 {
                        blend(base_rgb, [255, 255, 255], sheen)
                    } else {
                        base_rgb
                    };
                    let final_rgb = if seam_dim < 1.0 {
                        [
                            (f32::from(lit[0]) * seam_dim).round() as u8,
                            (f32::from(lit[1]) * seam_dim).round() as u8,
                            (f32::from(lit[2]) * seam_dim).round() as u8,
                        ]
                    } else {
                        lit
                    };
                    self.blend_pixel(x, y, final_rgb, 0.94 * cov);
                }
            }
        }

        self.stroke_rounded_rect(rect, r, 1.0, border);

        // Optional threshold tick markers (e.g. streaming target and DXGI budget).
        for mark in [target_mark, budget_mark].into_iter().flatten() {
            let (frac, color) = mark;
            if (0.01..=0.995).contains(&frac) && color[3] > 0 {
                let mx = (rect.x + rect.w * frac).clamp(rect.x + 1.5, rect.right() - 1.5);
                let tick_w = 1.8f32;
                let tick_rect = Rect::new(mx - tick_w * 0.5, rect.y - 1.5, tick_w, rect.h + 3.0);
                self.fill_rounded_rect(tick_rect, tick_w * 0.5, color);
            }
        }
    }

    /// Antialiased frame-time sparkline with translucent vertical area fill,
    /// dashed target reference lines, and color-coded pacing / spike segments.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_frametime_graph(
        &mut self,
        rect: Rect,
        radius: f32,
        samples_ms: &[f32],
        max_slots: usize,
        top_ms: f32,
        median_ms: f32,
        guides: &[(f32, [u8; 4])],
        stroke_w: f32,
        smooth_rgb: [u8; 3],
        moderate_rgb: [u8; 3],
        warn_rgb: [u8; 3],
        danger_rgb: [u8; 3],
        neon: Option<&[(f32, [u8; 4])]>,
    ) {
        if rect.w <= 4.0 || rect.h <= 4.0 || top_ms <= 0.0 {
            return;
        }
        let pad_x = 2.0f32;
        let pad_top = 3.0f32;
        let pad_bot = 2.0f32;
        let plot_x = rect.x + pad_x;
        let plot_w = (rect.w - 2.0 * pad_x).max(2.0);
        let plot_y = rect.y + pad_top;
        let plot_h = (rect.h - pad_top - pad_bot).max(2.0);
        let plot_bottom = plot_y + plot_h;

        let ms_to_y = |ms: f32| -> f32 {
            let frac = (ms / top_ms).clamp(0.0, 1.0);
            plot_bottom - frac * plot_h
        };

        // 1. Subtle dashed horizontal target guide lines (e.g. 16.7ms, 33.3ms).
        if let Some((gx0, gy0, gx1, gy1)) = self.pixel_bounds(rect, 0.0) {
            for &(guide_ms, color) in guides {
                if guide_ms <= 0.0 || guide_ms >= top_ms * 0.94 || color[3] == 0 {
                    continue;
                }
                let gy = ms_to_y(guide_ms).round() as u32;
                if gy < gy0 || gy >= gy1 {
                    continue;
                }
                let base_a = f32::from(color[3]) / 255.0;
                let rgb = [color[0], color[1], color[2]];
                let py = gy as f32 + 0.5;
                for x in gx0..gx1 {
                    // Clean 4px dash, 4px gap.
                    if ((x.wrapping_sub(gx0)) & 7) >= 4 {
                        continue;
                    }
                    let cov = (0.5 - sdf_rounded_rect(x as f32 + 0.5, py, rect, radius)).clamp(0.0, 1.0);
                    if cov > 0.0 {
                        self.blend_pixel(x, gy, rgb, base_a * cov);
                    }
                }
            }
        }

        let max_slots = max_slots.max(2);
        let take = samples_ms.len().min(max_slots);
        if take < 2 {
            return;
        }
        let slice = &samples_ms[samples_ms.len() - take..];
        let step_x = plot_w / (max_slots - 1) as f32;
        // Right-align so newest frame always hugs the right edge of the plot.
        let first_x = plot_x + (max_slots - take) as f32 * step_x;

        let classify_rgb = |ms: f32| -> [u8; 3] {
            let hitch_severe = median_ms > 1.0 && ms > median_ms * 2.15;
            let hitch_warn = median_ms > 1.0 && ms > median_ms * 1.5;
            if ms >= 50.0 || hitch_severe {
                danger_rgb
            } else if ms >= 33.5 || hitch_warn {
                warn_rgb
            } else if ms >= 20.5 {
                let t = ((ms - 20.5) / 13.0).clamp(0.0, 1.0);
                blend(smooth_rgb, moderate_rgb, t)
            } else {
                smooth_rgb
            }
        };

        let pts: Vec<(f32, f32, [u8; 3])> = slice
            .iter()
            .enumerate()
            .map(|(i, &ms)| {
                let x = first_x + i as f32 * step_x;
                let y = ms_to_y(ms);
                let mut rgb = classify_rgb(ms);
                // Neon line: steady frames follow the gradient across the
                // plot; hitches keep their warning colour.
                if let Some(stops) = neon
                    && rgb == smooth_rgb
                {
                    let c = sample_stops(stops, ((x - plot_x) / plot_w).clamp(0.0, 1.0));
                    rgb = [c[0], c[1], c[2]];
                }
                (x, y, rgb)
            })
            .collect();

        let Some((x0, y0, x1, y1)) = self.pixel_bounds(rect, 0.0) else {
            return;
        };
        let half_stroke = (stroke_w * 0.5).max(0.65);
        let n = pts.len();
        let inv_step = 1.0 / step_x.max(1e-4);

        for x in x0..x1 {
            let px = x as f32 + 0.5;
            if px < first_x - half_stroke - 1.0 || px > plot_x + plot_w + half_stroke + 1.0 {
                continue;
            }
            let f_idx = ((px - first_x) * inv_step).clamp(0.0, (n - 1) as f32);
            let i0 = (f_idx.floor() as usize).min(n - 2);
            let i1 = i0 + 1;
            let t = (f_idx - i0 as f32).clamp(0.0, 1.0);
            let curve_y = pts[i0].1 + (pts[i1].1 - pts[i0].1) * t;
            let col_rgb = blend(pts[i0].2, pts[i1].2, t);
            let in_fill_x = px >= first_x && px <= pts[n - 1].0;

            let seg_start = i0.saturating_sub(1);
            let seg_end = (i0 + 1).min(n - 2);
            let fill_span = (plot_bottom - curve_y).max(1.0);

            for y in y0..y1 {
                let py = y as f32 + 0.5;
                let clip_cov = (0.5 - sdf_rounded_rect(px, py, rect, radius)).clamp(0.0, 1.0);
                if clip_cov <= 0.0 {
                    continue;
                }

                // Translucent vertical gradient area fill underneath the curve.
                if neon.is_none() && in_fill_x && py >= curve_y && py <= rect.bottom() {
                    let depth = ((py - curve_y) / fill_span).clamp(0.0, 1.0);
                    let area_a = (0.34 * (1.0 - depth).powf(1.35) + 0.03) * clip_cov;
                    if area_a > 0.002 {
                        self.blend_pixel(x, y, col_rgb, area_a);
                    }
                }

                // Exact antialiased polyline stroke via local 3-segment SDF.
                let mut min_d = f32::MAX;
                let mut stroke_rgb = col_rgb;
                for s_idx in seg_start..=seg_end {
                    let (ax, ay, ac) = pts[s_idx];
                    let (bx, by, bc) = pts[s_idx + 1];
                    let d = sdf_segment(px, py, ax, ay, bx, by);
                    if d < min_d {
                        min_d = d;
                        stroke_rgb = if by < ay { bc } else { ac };
                    }
                }
                let line_cov = (half_stroke + 0.5 - min_d).clamp(0.0, 1.0);
                if neon.is_some() {
                    // Soft glow around the neon line.
                    let glow_r = half_stroke + 3.5;
                    if min_d < glow_r && line_cov < 1.0 {
                        let g = 1.0 - (min_d / glow_r).clamp(0.0, 1.0);
                        self.blend_pixel(x, y, stroke_rgb, 0.30 * g * g * clip_cov);
                    }
                }
                if line_cov > 0.0 {
                    // Bright crisp core stroke.
                    let bright = blend(stroke_rgb, [255, 255, 255], 0.16);
                    self.blend_pixel(x, y, bright, 0.96 * line_cov * clip_cov);
                }
            }
        }
    }

    /// Measures `(width, height)` in pixels of `text` in `style` at `size_px`.
    pub(crate) fn measure_text(style: FontStyle, size_px: f32, text: &str) -> (f32, f32) {
        let (style, size_px, text) = signage(style, size_px, text);
        let text = &*text;
        if text.is_empty() || size_px <= 0.5 {
            return (0.0, size_px.max(0.0));
        }
        if let Some((w, h)) = text_engine::measure(style, size_px, text) {
            return (w as f32, h as f32);
        }
        // Fallback bitmap font estimate
        let scale = (size_px / 16.0).max(0.45);
        let w = text.chars().count() as f32 * 11.0 * scale;
        let h = 18.0 * scale;
        (w, h)
    }

    /// Draws `text` at `(x, y)` (top of text cell) with `align`, returning drawn width.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_text(
        &mut self,
        x: f32,
        y: f32,
        style: FontStyle,
        size_px: f32,
        color: [u8; 4],
        align: TextAlign,
        text: &str,
    ) -> f32 {
        let (style, size_px, text) = signage(style, size_px, text);
        let text = &*text;
        if text.is_empty() || size_px <= 0.5 || color[3] == 0 {
            return 0.0;
        }
        if let Some(glyph) = text_engine::rasterize(style, size_px, text) {
            let (gw, gh, y_bias) = (glyph.w, glyph.h, glyph.y_bias);
            let x0 = match align {
                TextAlign::Left => x,
                TextAlign::Center => x - gw as f32 * 0.5,
                TextAlign::Right => x - gw as f32,
            }
            .round() as i32;
            let y0 = (y + y_bias).round() as i32;
            let clip = self.clip_rect();
            let cx0 = clip.x.floor().max(0.0) as i32;
            let cy0 = clip.y.floor().max(0.0) as i32;
            let cx1 = clip.right().ceil().min(self.width as f32) as i32;
            let cy1 = clip.bottom().ceil().min(self.height as f32) as i32;
            let base_a = f32::from(color[3]) / 255.0;
            let rgb = [color[0], color[1], color[2]];

            let start_y = (cy0 - y0).max(0) as u32;
            let end_y = (cy1 - y0).clamp(0, gh as i32) as u32;
            let start_x = (cx0 - x0).max(0) as u32;
            let end_x = (cx1 - x0).clamp(0, gw as i32) as u32;
            for gy in start_y..end_y {
                let py = (y0 + gy as i32) as u32;
                let row = (gy * gw) as usize;
                for gx in start_x..end_x {
                    let m = glyph.mask[row + gx as usize];
                    if m > 0 {
                        let px = (x0 + gx as i32) as u32;
                        self.blend_pixel(px, py, rgb, base_a * (f32::from(m) / 255.0));
                    }
                }
            }
            return glyph.advance as f32;
        }

        // Pure-Rust Scale2x fallback if GDI is unavailable.
        self.draw_text_fallback(x, y, size_px, color, align, text)
    }

    /// Draws left-aligned text clipped cleanly with an ellipsis (`"..."`) if it
    /// exceeds `max_w` pixels.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_text_ellipsis(
        &mut self,
        x: f32,
        y: f32,
        max_w: f32,
        style: FontStyle,
        size_px: f32,
        color: [u8; 4],
        text: &str,
    ) -> f32 {
        if text.is_empty() || max_w <= 2.0 {
            return 0.0;
        }
        let (w, _) = Self::measure_text(style, size_px, text);
        if w <= max_w {
            return self.draw_text(x, y, style, size_px, color, TextAlign::Left, text);
        }
        let fitted = truncate_with_ellipsis(style, size_px, text, max_w);
        self.draw_text(x, y, style, size_px, color, TextAlign::Left, &fitted)
    }

    /// Word-wraps `text` into at most `max_lines` lines fitting within `max_w` px.
    /// Falls back to character-level breaking for long space-less tokens (such as CJK).
    pub(crate) fn wrap_text(
        style: FontStyle,
        size_px: f32,
        text: &str,
        max_w: f32,
        max_lines: usize,
    ) -> Vec<String> {
        if text.trim().is_empty() || max_w <= 4.0 || max_lines == 0 {
            return Vec::new();
        }
        let mut lines: Vec<String> = Vec::new();
        let mut current = String::new();
        for word in text.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_owned()
            } else {
                format!("{current} {word}")
            };
            let (cw, _) = Self::measure_text(style, size_px, &candidate);
            if cw <= max_w {
                current = candidate;
                continue;
            }
            if !current.is_empty() {
                lines.push(current);
                if lines.len() == max_lines {
                    let last = lines.last_mut().expect("just pushed");
                    *last = truncate_with_ellipsis(style, size_px, &format!("{last} ..."), max_w);
                    return lines;
                }
                current = String::new();
            }
            let (ww, _) = Self::measure_text(style, size_px, word);
            if ww <= max_w {
                current = word.to_owned();
                continue;
            }
            // Break long space-less words (e.g. Chinese/Japanese sentences) by Unicode scalar.
            let mut rest = word;
            while !rest.is_empty() {
                let (rw, _) = Self::measure_text(style, size_px, rest);
                if rw <= max_w {
                    current = rest.to_owned();
                    break;
                }
                if lines.len() + 1 == max_lines {
                    lines.push(truncate_with_ellipsis(style, size_px, rest, max_w));
                    return lines;
                }
                let mut take = 0usize;
                for (byte_idx, ch) in rest.char_indices() {
                    let next = byte_idx + ch.len_utf8();
                    let (pw, _) = Self::measure_text(style, size_px, &rest[..next]);
                    if pw > max_w && take > 0 {
                        break;
                    }
                    take = next;
                    if pw > max_w {
                        break;
                    }
                }
                lines.push(rest[..take].to_owned());
                rest = &rest[take..];
            }
        }
        if !current.is_empty() {
            let (cw, _) = Self::measure_text(style, size_px, &current);
            if cw > max_w {
                current = truncate_with_ellipsis(style, size_px, &current, max_w);
            }
            lines.push(current);
        }
        lines
    }

    fn draw_text_fallback(
        &mut self,
        x: f32,
        y: f32,
        size_px: f32,
        color: [u8; 4],
        align: TextAlign,
        text: &str,
    ) -> f32 {
        let k = (size_px / 18.0).max(0.45);
        let step = 11.0 * k;
        let total_w = text.chars().count() as f32 * step;
        let mut cur_x = match align {
            TextAlign::Left => x,
            TextAlign::Center => x - total_w * 0.5,
            TextAlign::Right => x - total_w,
        };
        let base_a = f32::from(color[3]) / 255.0;
        let rgb = [color[0], color[1], color[2]];
        let clip = self.clip_rect();
        for c in text.chars() {
            if c == ' ' {
                cur_x += step;
                continue;
            }
            let glyph = font::glyph(c);
            let x0 = cur_x.round() as i32;
            let y0 = y.round() as i32;
            let gw = (10.0 * k).ceil() as i32;
            let gh = (18.0 * k).ceil() as i32;
            for dy in 0..gh {
                let py = y0 + dy;
                if (py as f32) < clip.y || (py as f32) >= clip.bottom() || py < 0 || py >= self.height as i32 {
                    continue;
                }
                let gy = ((dy as f32 / k) as usize).min(glyph.len() - 1);
                for dx in 0..gw {
                    let px = x0 + dx;
                    if (px as f32) < clip.x || (px as f32) >= clip.right() || px < 0 || px >= self.width as i32 {
                        continue;
                    }
                    let gx = ((dx as f32 / k) as usize).min(glyph[gy].len() - 1);
                    if glyph[gy][gx] {
                        self.blend_pixel(px as u32, py as u32, rgb, base_a);
                    }
                }
            }
            cur_x += step;
        }
        total_w
    }
}

fn truncate_with_ellipsis(style: FontStyle, size_px: f32, text: &str, max_w: f32) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        while candidate.ends_with(' ') {
            candidate.pop();
        }
        candidate.push_str("...");
        let (w, _) = Canvas::measure_text(style, size_px, &candidate);
        if w <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        return "...".to_owned();
    }
    let mut out: String = chars[..lo].iter().collect();
    while out.ends_with(' ') {
        out.pop();
    }
    out.push_str("...");
    out
}

/// 4× supersampled TrueType text engine backed by Windows GDI (`gdi32.dll`).
mod text_engine {
    use std::rc::Rc;

    use super::FontStyle;

    pub(super) struct RasterizedText {
        pub(super) w: u32,
        pub(super) h: u32,
        pub(super) advance: u32,
        pub(super) y_bias: f32,
        pub(super) mask: Vec<u8>,
    }

    pub(super) fn measure(style: FontStyle, size_px: f32, text: &str) -> Option<(u32, u32)> {
        #[cfg(windows)]
        {
            win::measure(style, size_px, text)
        }
        #[cfg(not(windows))]
        {
            let _ = (style, size_px, text);
            None
        }
    }

    pub(super) fn rasterize(
        style: FontStyle,
        size_px: f32,
        text: &str,
    ) -> Option<Rc<RasterizedText>> {
        #[cfg(windows)]
        {
            win::rasterize(style, size_px, text)
        }
        #[cfg(not(windows))]
        {
            let _ = (style, size_px, text);
            None
        }
    }

    #[cfg(windows)]
    mod win {
        use std::cell::RefCell;
        use std::collections::HashMap;
        use std::ffi::c_void;
        use std::rc::Rc;

        use super::{FontStyle, RasterizedText};

        #[repr(C)]
        struct BitmapInfoHeader {
            size: u32,
            width: i32,
            height: i32,
            planes: u16,
            bit_count: u16,
            compression: u32,
            size_image: u32,
            x_pels_per_meter: i32,
            y_pels_per_meter: i32,
            clr_used: u32,
            clr_important: u32,
        }

        #[repr(C)]
        struct BitmapInfo {
            header: BitmapInfoHeader,
            colors: [u32; 1],
        }

        #[repr(C)]
        #[derive(Default)]
        struct GdiSize {
            cx: i32,
            cy: i32,
        }

        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
            fn DeleteDC(hdc: *mut c_void) -> i32;
            fn CreateDIBSection(
                hdc: *mut c_void,
                info: *const BitmapInfo,
                usage: u32,
                bits: *mut *mut c_void,
                section: *mut c_void,
                offset: u32,
            ) -> *mut c_void;
            fn SelectObject(hdc: *mut c_void, object: *mut c_void) -> *mut c_void;
            fn DeleteObject(object: *mut c_void) -> i32;
            #[allow(clippy::too_many_arguments)]
            fn CreateFontW(
                height: i32,
                width: i32,
                escapement: i32,
                orientation: i32,
                weight: i32,
                italic: u32,
                underline: u32,
                strikeout: u32,
                charset: u32,
                out_precision: u32,
                clip_precision: u32,
                quality: u32,
                pitch_and_family: u32,
                face: *const u16,
            ) -> *mut c_void;
            fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
            fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
            fn TextOutW(hdc: *mut c_void, x: i32, y: i32, text: *const u16, count: i32) -> i32;
            fn GetTextExtentPoint32W(
                hdc: *mut c_void,
                text: *const u16,
                count: i32,
                size: *mut GdiSize,
            ) -> i32;
            fn GetTextFaceW(hdc: *mut c_void, count: i32, face: *mut u16) -> i32;
            fn GdiFlush() -> i32;
            fn AddFontMemResourceEx(
                data: *const c_void,
                len: u32,
                reserved: *mut c_void,
                fonts: *mut u32,
            ) -> *mut c_void;
        }

        /// Tequila's own display face, private to this process: Unbounded
        /// for headings, tags and the big numbers (SIL OFL 1.1, see
        /// `overlay/fonts`). Body text stays in Segoe UI.
        const SIGN_HEAVY: &str = "Unbounded ExtraBold";
        const SIGN: &str = "Unbounded SemiBold";

        static EMBEDDED_FONTS: [&[u8]; 2] = [
            include_bytes!("fonts/Unbounded-ExtraBold.ttf"),
            include_bytes!("fonts/Unbounded-SemiBold.ttf"),
        ];

        fn register_embedded_fonts() {
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| {
                for data in EMBEDDED_FONTS {
                    let mut count = 0u32;
                    // SAFETY: GDI copies the bytes; the static outlives the call.
                    let handle = unsafe {
                        AddFontMemResourceEx(
                            data.as_ptr().cast(),
                            data.len() as u32,
                            std::ptr::null_mut(),
                            &mut count,
                        )
                    };
                    if handle.is_null() {
                        tracing::warn!("overlay: an embedded font was refused by GDI; using Segoe UI");
                    }
                }
            });
        }

        const TRANSPARENT: i32 = 1;
        const DEFAULT_CHARSET: u32 = 1;
        const OUT_TT_PRECIS: u32 = 4;
        const CLIP_DEFAULT_PRECIS: u32 = 0;
        const ANTIALIASED_QUALITY: u32 = 4;
        const VARIABLE_SWISS: u32 = 2 | (2 << 4);
        const FIXED_MODERN: u32 = 1 | (3 << 4);

        thread_local! {
            static ENGINE: RefCell<Option<GdiEngine>> = const { RefCell::new(None) };
        }

        struct FontSpec {
            face_name: &'static str,
            weight: i32,
            fixed: bool,
            tabular_digits: bool,
            y_bias_ratio: f32,
        }

        struct GdiEngine {
            dc: *mut c_void,
            bitmap: *mut c_void,
            bits: *mut u8,
            bw: u32,
            bh: u32,
            resolved: HashMap<FontStyle, FontSpec>,
            fonts: HashMap<(FontStyle, u32), *mut c_void>,
            masks: HashMap<(FontStyle, u32, String), Rc<RasterizedText>>,
            measures: HashMap<(FontStyle, u32, String), (u32, u32)>,
        }

        impl Drop for GdiEngine {
            fn drop(&mut self) {
                unsafe {
                    if !self.dc.is_null() {
                        DeleteDC(self.dc);
                    }
                    if !self.bitmap.is_null() {
                        DeleteObject(self.bitmap);
                    }
                    for &font in self.fonts.values() {
                        if !font.is_null() {
                            DeleteObject(font);
                        }
                    }
                }
            }
        }

        impl GdiEngine {
            fn new() -> Option<Self> {
                register_embedded_fonts();
                let (bw, bh) = (4096u32, 512u32);
                let info = BitmapInfo {
                    header: BitmapInfoHeader {
                        size: size_of::<BitmapInfoHeader>() as u32,
                        width: bw as i32,
                        height: -(bh as i32),
                        planes: 1,
                        bit_count: 32,
                        compression: 0,
                        size_image: 0,
                        x_pels_per_meter: 0,
                        y_pels_per_meter: 0,
                        clr_used: 0,
                        clr_important: 0,
                    },
                    colors: [0],
                };
                unsafe {
                    let dc = CreateCompatibleDC(std::ptr::null_mut());
                    if dc.is_null() {
                        return None;
                    }
                    let mut bits: *mut c_void = std::ptr::null_mut();
                    let bitmap = CreateDIBSection(
                        dc,
                        &info,
                        0,
                        &mut bits,
                        std::ptr::null_mut(),
                        0,
                    );
                    if bitmap.is_null() || bits.is_null() {
                        if !bitmap.is_null() {
                            DeleteObject(bitmap);
                        }
                        DeleteDC(dc);
                        return None;
                    }
                    SelectObject(dc, bitmap);
                    SetBkMode(dc, TRANSPARENT);
                    SetTextColor(dc, 0x00FF_FFFF);
                    Some(Self {
                        dc,
                        bitmap,
                        bits: bits.cast(),
                        bw,
                        bh,
                        resolved: HashMap::new(),
                        fonts: HashMap::new(),
                        masks: HashMap::new(),
                        measures: HashMap::new(),
                    })
                }
            }

            fn probe_face(&self, name: &str, weight: i32) -> bool {
                let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
                unsafe {
                    let font = CreateFontW(
                        -24,
                        0,
                        0,
                        0,
                        weight,
                        0,
                        0,
                        0,
                        DEFAULT_CHARSET,
                        OUT_TT_PRECIS,
                        CLIP_DEFAULT_PRECIS,
                        ANTIALIASED_QUALITY,
                        VARIABLE_SWISS,
                        wide.as_ptr(),
                    );
                    if font.is_null() {
                        return false;
                    }
                    let prev = SelectObject(self.dc, font);
                    let mut buf = [0u16; 64];
                    let n = GetTextFaceW(self.dc, buf.len() as i32, buf.as_mut_ptr());
                    SelectObject(self.dc, prev);
                    DeleteObject(font);
                    let len = (n.max(0) as usize).min(buf.len());
                    let got = String::from_utf16_lossy(&buf[..len]);
                    got.trim_end_matches('\0').eq_ignore_ascii_case(name)
                }
            }

            fn spec(&mut self, style: FontStyle) -> &FontSpec {
                if !self.resolved.contains_key(&style) {
                    let spec = match style {
                        FontStyle::Display => {
                            if self.probe_face(SIGN_HEAVY, 800) {
                                FontSpec {
                                    face_name: SIGN_HEAVY,
                                    weight: 800,
                                    fixed: false,
                                    tabular_digits: false,
                                    y_bias_ratio: -0.02,
                                }
                            } else if self.probe_face("Bahnschrift SemiBold", 600) {
                                FontSpec {
                                    face_name: "Bahnschrift SemiBold",
                                    weight: 600,
                                    fixed: false,
                                    tabular_digits: false,
                                    y_bias_ratio: -0.02,
                                }
                            } else {
                                FontSpec {
                                    face_name: "Segoe UI",
                                    weight: 700,
                                    fixed: false,
                                    tabular_digits: false,
                                    y_bias_ratio: 0.0,
                                }
                            }
                        }
                        FontStyle::Ui => FontSpec {
                            face_name: "Segoe UI",
                            weight: 400,
                            fixed: false,
                            tabular_digits: false,
                            y_bias_ratio: 0.0,
                        },
                        FontStyle::UiSemi => {
                            if self.probe_face("Segoe UI Semibold", 600) {
                                FontSpec {
                                    face_name: "Segoe UI Semibold",
                                    weight: 600,
                                    fixed: false,
                                    tabular_digits: false,
                                    y_bias_ratio: 0.0,
                                }
                            } else {
                                FontSpec {
                                    face_name: "Segoe UI",
                                    weight: 600,
                                    fixed: false,
                                    tabular_digits: false,
                                    y_bias_ratio: 0.0,
                                }
                            }
                        }
                        FontStyle::UiBold => {
                            let sign = self.probe_face(SIGN_HEAVY, 800);
                            FontSpec {
                                face_name: if sign { SIGN_HEAVY } else { "Segoe UI" },
                                weight: if sign { 800 } else { 700 },
                                fixed: false,
                                tabular_digits: false,
                                y_bias_ratio: 0.0,
                            }
                        }
                        FontStyle::Numeric => {
                            if self.probe_face(SIGN, 600) {
                                FontSpec {
                                    face_name: SIGN,
                                    weight: 600,
                                    fixed: false,
                                    tabular_digits: true,
                                    y_bias_ratio: -0.02,
                                }
                            } else if self.probe_face("Bahnschrift SemiBold", 600) {
                                FontSpec {
                                    face_name: "Bahnschrift SemiBold",
                                    weight: 600,
                                    fixed: false,
                                    tabular_digits: true,
                                    y_bias_ratio: -0.02,
                                }
                            } else {
                                FontSpec {
                                    face_name: "Segoe UI",
                                    weight: 600,
                                    fixed: false,
                                    tabular_digits: true,
                                    y_bias_ratio: 0.0,
                                }
                            }
                        }
                        FontStyle::NumericBody => {
                            let bahn = self.probe_face("Bahnschrift SemiBold", 600);
                            FontSpec {
                                face_name: if bahn { "Bahnschrift SemiBold" } else { "Segoe UI" },
                                weight: 600,
                                fixed: false,
                                tabular_digits: true,
                                y_bias_ratio: if bahn { -0.02 } else { 0.0 },
                            }
                        }
                        FontStyle::Mono => {
                            if self.probe_face("Consolas", 600) {
                                FontSpec {
                                    face_name: "Consolas",
                                    weight: 600,
                                    fixed: true,
                                    tabular_digits: false,
                                    y_bias_ratio: -0.01,
                                }
                            } else {
                                FontSpec {
                                    face_name: "Segoe UI",
                                    weight: 600,
                                    fixed: false,
                                    tabular_digits: false,
                                    y_bias_ratio: 0.0,
                                }
                            }
                        }
                    };
                    self.resolved.insert(style, spec);
                }
                &self.resolved[&style]
            }

            fn select_font(&mut self, style: FontStyle, pixel_height: u32) -> (bool, f32) {
                let (face_name, weight, fixed, tabular_digits, y_bias_ratio) = {
                    let s = self.spec(style);
                    (s.face_name, s.weight, s.fixed, s.tabular_digits, s.y_bias_ratio)
                };
                let key = (style, pixel_height.max(1));
                let font = *self.fonts.entry(key).or_insert_with(|| {
                    let wide: Vec<u16> = face_name.encode_utf16().chain([0]).collect();
                    unsafe {
                        CreateFontW(
                            -(key.1 as i32),
                            0,
                            0,
                            0,
                            weight,
                            0,
                            0,
                            0,
                            DEFAULT_CHARSET,
                            OUT_TT_PRECIS,
                            CLIP_DEFAULT_PRECIS,
                            ANTIALIASED_QUALITY,
                            if fixed { FIXED_MODERN } else { VARIABLE_SWISS },
                            wide.as_ptr(),
                        )
                    }
                });
                unsafe {
                    SelectObject(self.dc, font);
                }
                (tabular_digits, y_bias_ratio)
            }

            fn supersample(&self, size_px: f32) -> u32 {
                (self.bh / (size_px.ceil().max(1.0) as u32 * 2)).clamp(1, 4)
            }

            fn tabular_places(&self, wide: &[u16]) -> (Vec<i32>, u32) {
                let char_w = |unit: u16| -> i32 {
                    let mut sz = GdiSize::default();
                    unsafe { GetTextExtentPoint32W(self.dc, &unit, 1, &mut sz) };
                    sz.cx.max(0)
                };
                let digit_cell = (u16::from(b'0')..=u16::from(b'9'))
                    .map(char_w)
                    .max()
                    .unwrap_or(0);
                let mut x = 0i32;
                let places = wide
                    .iter()
                    .map(|&u| {
                        let own = char_w(u);
                        let is_digit = (u16::from(b'0')..=u16::from(b'9')).contains(&u);
                        let room = if is_digit { digit_cell } else { own };
                        let at = x + (room - own) / 2;
                        x += room;
                        at
                    })
                    .collect();
                (places, x.max(0) as u32)
            }

            fn measure_cached(&mut self, style: FontStyle, size_px: f32, text: &str) -> (u32, u32) {
                let q = (size_px * 4.0).round() as u32;
                let key = (style, q, text.to_owned());
                if let Some(&hit) = self.measures.get(&key) {
                    return hit;
                }
                if self.measures.len() > 4096 {
                    self.measures.clear();
                }
                let times = self.supersample(size_px);
                let scaled_h = (size_px * times as f32).round().max(1.0) as u32;
                let (tabular, _) = self.select_font(style, scaled_h);
                let wide: Vec<u16> = text.encode_utf16().collect();
                let mut sz = GdiSize::default();
                unsafe {
                    GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut sz);
                }
                let use_tabular = tabular
                    && wide.iter().any(|u| (u16::from(b'0')..=u16::from(b'9')).contains(u))
                    && !wide.iter().any(|u| (0xD800..0xE000).contains(u));
                if use_tabular {
                    let (_, total) = self.tabular_places(&wide);
                    sz.cx = total as i32;
                }
                let out = (
                    (sz.cx.max(0) as u32).div_ceil(times),
                    (sz.cy.max(1) as u32).div_ceil(times),
                );
                self.measures.insert(key, out);
                out
            }

            fn rasterize_cached(
                &mut self,
                style: FontStyle,
                size_px: f32,
                text: &str,
            ) -> Option<Rc<RasterizedText>> {
                let q = (size_px * 4.0).round() as u32;
                let key = (style, q, text.to_owned());
                if let Some(hit) = self.masks.get(&key) {
                    return Some(Rc::clone(hit));
                }
                if self.masks.len() > 2500 {
                    self.masks.clear();
                }
                let times = self.supersample(size_px);
                let scaled_h = (size_px * times as f32).round().max(1.0) as u32;
                let (tabular, y_bias_ratio) = self.select_font(style, scaled_h);
                let wide: Vec<u16> = text.encode_utf16().collect();
                let mut sz = GdiSize::default();
                unsafe {
                    GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut sz);
                }
                let use_tabular = tabular
                    && wide.iter().any(|u| (u16::from(b'0')..=u16::from(b'9')).contains(u))
                    && !wide.iter().any(|u| (0xD800..0xE000).contains(u));
                let places = use_tabular.then(|| self.tabular_places(&wide));
                if let Some((_, total)) = &places {
                    sz.cx = *total as i32;
                }
                let advance = (sz.cx.max(1) as u32).div_ceil(times);
                let w = (advance + 3).min(self.bw / times).max(1);
                let h = ((sz.cy.max(1) as u32).div_ceil(times) + 2)
                    .min(self.bh / times)
                    .max(1);
                let (lw, lh) = (w * times, h * times);
                unsafe {
                    for row in 0..lh {
                        std::ptr::write_bytes(
                            self.bits.add((row * self.bw * 4) as usize),
                            0,
                            (lw * 4) as usize,
                        );
                    }
                    if let Some((places, _)) = &places {
                        for (unit, &at) in wide.iter().zip(places) {
                            TextOutW(self.dc, at, 0, unit, 1);
                        }
                    } else {
                        TextOutW(self.dc, 0, 0, wide.as_ptr(), wide.len() as i32);
                    }
                    GdiFlush();
                }
                let mut sum = vec![0u32; (w * h) as usize];
                unsafe {
                    for row in 0..lh {
                        let dst_row = ((row / times) * w) as usize;
                        let src_row = (row * self.bw * 4) as usize;
                        for col in 0..lw {
                            let p = self.bits.add(src_row + (col * 4) as usize);
                            let cover = (*p).max(*p.add(1)).max(*p.add(2));
                            sum[dst_row + (col / times) as usize] += u32::from(cover);
                        }
                    }
                }
                let whole = (times * times * 255) as f32;
                let mask = sum
                    .into_iter()
                    .map(|v| {
                        if v == 0 {
                            0
                        } else {
                            ((v as f32 / whole).powf(0.84) * 255.0).round().min(255.0) as u8
                        }
                    })
                    .collect();
                let made = Rc::new(RasterizedText {
                    w,
                    h,
                    advance,
                    y_bias: size_px * y_bias_ratio,
                    mask,
                });
                self.measures
                    .insert(key.clone(), (advance, (sz.cy.max(1) as u32).div_ceil(times)));
                self.masks.insert(key, Rc::clone(&made));
                Some(made)
            }
        }

        pub(super) fn measure(style: FontStyle, size_px: f32, text: &str) -> Option<(u32, u32)> {
            ENGINE.with(|cell| {
                let mut guard = cell.borrow_mut();
                if guard.is_none() {
                    *guard = GdiEngine::new();
                }
                guard.as_mut().map(|e| e.measure_cached(style, size_px, text))
            })
        }

        pub(super) fn rasterize(
            style: FontStyle,
            size_px: f32,
            text: &str,
        ) -> Option<Rc<RasterizedText>> {
            ENGINE.with(|cell| {
                let mut guard = cell.borrow_mut();
                if guard.is_none() {
                    *guard = GdiEngine::new();
                }
                guard.as_mut().and_then(|e| e.rasterize_cached(style, size_px, text))
            })
        }
    }
}
