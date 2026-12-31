//! The small panel, in Darner's look (its `overlay/painted/`): one thin strip over a shade, flush in its corner so that the game's own HUD stays free:
//! how many frames a second, how long one takes and the slowest hundredth of the last minute's, how busy the card and the processor are, and the
//! memory of both.
//!
//! Its labels never change and most of its figures seldom do, so a word that was drawn is kept ([`Pen`]; `LARP_PC_OVERLAY_OPT=0`: each is drawn anew).
use std::sync::{Arc, OnceLock};

use windows_sys::Win32::Graphics::Gdi::*;

use super::super::page::Colour;
use super::super::paint::Canvas;
use super::draw::{wide, width};
use super::look::{Look, Part};

const WHITE: Colour = [255, 255, 255];
const LABEL: Colour = [213, 162, 212];
const SHOWN: Colour = [253, 116, 175];
const FULL: Colour = [255, 110, 110];
/// It is laid out for a screen so many lines high.
const LINES: f32 = 941.0;
/// How large its text is there, how much larger the figures are, and the room at both ends.
const SIZE: f32 = 14.0;
const FIGURES: f32 = 1.2;
const PAD: f32 = 10.0;
/// How high the strip is.
const HIGH: f32 = 28.0;
/// On either side of the line between two figures, and between a figure and its label.
const AROUND: f32 = 8.0;
const BESIDE: f32 = 5.0;

/// What there is to say. What is not known is left out, but for how fast the game runs.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Few {
    /// Milliseconds: of a frame, and of the slowest hundredth.
    pub(super) frame: Option<f32>,
    pub(super) slow: Option<f32>,
    /// Pictures a second, if some are generated.
    pub(super) shown: Option<u32>,
    /// Percent.
    pub(super) card: Option<f32>,
    pub(super) processor: Option<f32>,
    pub(super) celsius: Option<u32>,
    /// Bytes: of the card's memory used and given, and of the PC's that the game has.
    pub(super) card_memory: Option<[u64; 2]>,
    pub(super) memory: Option<u64>,
}

/// What it says.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Said {
    words: Vec<(String, Kind)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Figure,
    /// ... of the pictures a second with generated ones.
    Shown,
    Label,
    /// A label its figure follows.
    Before,
    /// Memory that is full.
    Full,
    /// A line between two figures.
    Line,
}

impl Said {
    pub(super) fn of(few: &Few, look: &Look) -> Said {
        let known = |v: Option<f32>| v.filter(|v| v.is_finite() && *v > 0.0);
        let percent = |v: Option<f32>| v.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0));
        let rate = |ms: f32| format!("{:.0}", (1000.0 / ms).min(9999.0));
        let mut said = Said { words: vec![(known(few.frame).map_or("-".into(), rate), Kind::Figure), ("FPS".into(), Kind::Label)] };
        if let Some(n) = few.shown {
            said.add([("FG".into(), Kind::Before), (n.to_string(), Kind::Shown)]);
        }
        if let Some(ms) = known(few.frame).filter(|_| look.detail) {
            said.add([(format!("{ms:.1}"), Kind::Figure), ("ms".into(), Kind::Label)]);
        }
        if let Some(ms) = known(few.slow).filter(|_| look.detail) {
            said.add([("1%".into(), Kind::Before), (rate(ms), Kind::Figure)]);
        }
        if let Some(busy) = percent(few.card).filter(|_| look.has(Part::Gpu)) {
            let warm = few.celsius.map_or(String::new(), |c| format!(" {c}°"));
            said.add([("GPU".into(), Kind::Before), (format!("{busy:.0}%{warm}"), Kind::Figure)]);
        }
        if let Some(busy) = percent(few.processor).filter(|_| look.has(Part::Cpu)) {
            said.add([("CPU".into(), Kind::Before), (format!("{busy:.0}%"), Kind::Figure)]);
        }
        let gigabytes = |bytes: u64| bytes as f64 / f64::from(1 << 30);
        if let Some([used, given]) = few.card_memory.filter(|m| *m != [0, 0] && look.has(Part::Memory)) {
            let of = if given > 0 { format!("/{:.1}", gigabytes(given)) } else { String::new() };
            // (Beyond what Windows gives, the card's memory is swapped.)
            let kind = if given > 0 && used > given { Kind::Full } else { Kind::Figure };
            said.add([("VRAM".into(), Kind::Before), (format!("{:.1}{of}G", gigabytes(used)), kind)]);
        }
        if let Some(bytes) = few.memory.filter(|&m| m > 0 && look.detail && look.has(Part::Memory)) {
            said.add([("RAM".into(), Kind::Before), (format!("{:.1}G", gigabytes(bytes)), Kind::Figure)]);
        }
        said
    }

    fn add(&mut self, two: [(String, Kind); 2]) {
        self.words.push((String::new(), Kind::Line));
        self.words.extend(two);
    }

    /// Its size and texels for a picture so many lines high, `scale` times as large as usual. The shade: how strong it is, and its colours at the
    /// corners (top left, top right, bottom left, bottom right).
    pub(super) fn paint(&self, pen: &mut Pen, height: u32, scale: f32, strength: f32, colours: &[Colour; 4]) -> ([u32; 2], Vec<u32>) {
        let k = (height as f32 / LINES).max(0.5) * scale;
        let (mut x, mut first, mut drawn, mut lines) = (PAD, true, Vec::new(), Vec::new());
        for (text, kind) in &self.words {
            if *kind == Kind::Line {
                lines.push(((x + AROUND) * k).round() as i32);
                x += 2.0 * AROUND;
                first = true;
                continue;
            }
            let figure = matches!(kind, Kind::Figure | Kind::Shown | Kind::Full);
            if !std::mem::take(&mut first) {
                x += BESIDE;
            }
            // (Every text's middle on the line's; the figures' letters sit a little lower than the others'.)
            let (size, lift) = if figure { (SIZE * FIGURES, 1.5) } else { (SIZE, 0.0) };
            let y = (HIGH / 2.0 - lift - size * 0.62) * k + if figure { size * k * 0.08 } else { 0.0 };
            let colour = match kind {
                Kind::Figure => WHITE,
                Kind::Shown => SHOWN,
                Kind::Full => FULL,
                _ => LABEL,
            };
            let mask = pen.write(text, size * k, figure);
            let wide = mask.size[0] as f32;
            drawn.push(([(x * k).round() as i32, y.round() as i32], mask, colour, ((size * k) / 14.0).round().max(1.0) as i32));
            x += wide / k;
        }
        let size = [((x + PAD) * k).ceil() as u32, (HIGH * k).round() as u32];
        let mut laid = Laid { size, texels: vec![[0; 4]; (size[0] * size[1]) as usize] };
        for (at, mask, colour, off) in &drawn {
            // (A dark halo, so that it can be read over a bright picture too.)
            const BLACK: Colour = [0; 3];
            let off = *off;
            for (by, colour, covers) in
                [([off, off], BLACK, 0.8), ([off, 0], BLACK, 0.55), ([0, off], BLACK, 0.55), ([-off, 0], BLACK, 0.3), ([0, -off], BLACK, 0.3), ([0, 0], *colour, 1.0)]
            {
                laid.put([at[0] + by[0], at[1] + by[1]], mask, colour, covers);
            }
        }
        let line = Mask { size: [(k.round() as u32).max(1), size[1] / 2], covers: vec![90; ((k.round() as u32).max(1) * (size[1] / 2)) as usize] };
        lines.iter().for_each(|&x| laid.put([x, size[1] as i32 / 4], &line, WHITE, 1.0));
        laid.shade(strength, colours);
        (size, laid.texels.iter().map(|&[r, g, b, a]| u32::from_be_bytes([a, r, g, b])).collect())
    }
}

/// Texels: red, green, blue, all multiplied by the fourth, how much they cover.
struct Laid {
    size: [u32; 2],
    texels: Vec<[u8; 4]>,
}

impl Laid {
    fn put(&mut self, at: [i32; 2], mask: &Mask, [r, g, b]: Colour, covers: f32) {
        for (i, &m) in mask.covers.iter().enumerate().filter(|(_, m)| **m > 0) {
            let [x, y] = [at[0] + (i as u32 % mask.size[0]) as i32, at[1] + (i as u32 / mask.size[0]) as i32];
            if x < 0 || y < 0 || x >= self.size[0] as i32 || y >= self.size[1] as i32 {
                continue;
            }
            let a = covers * f32::from(m) / 255.0;
            let texel = &mut self.texels[y as usize * self.size[0] as usize + x as usize];
            for (old, new) in texel.iter_mut().zip([r, g, b, 255]) {
                *old = (f32::from(new) * a + f32::from(*old) * (1.0 - a)).round() as u8;
            }
        }
    }

    /// Lays the shade under it all.
    fn shade(&mut self, strength: f32, colours: &[Colour; 4]) {
        let [w, h] = self.size;
        for (i, texel) in self.texels.iter_mut().enumerate() {
            let [x, y] = [(i as u32 % w) as f32 / (w.max(2) - 1) as f32, (i as u32 / w) as f32 / (h.max(2) - 1) as f32];
            let under = strength.clamp(0.0, 1.0) * (1.0 - f32::from(texel[3]) / 255.0);
            for c in 0..3 {
                let [a, b, d, e] = colours.map(|colour| f32::from(colour[c]));
                let (top, bottom) = (a + (b - a) * x, d + (e - d) * x);
                texel[c] = (f32::from(texel[c]) + under * (top + (bottom - top) * y)).round() as u8;
            }
            texel[3] = (f32::from(texel[3]) + under * 255.0).round() as u8;
        }
    }
}

/// How much a text covers of each texel (0 to 255).
struct Mask {
    size: [u32; 2],
    covers: Vec<u8>,
}

/// Draws words larger than they are wanted and makes them smaller: Windows fits small letters to the texels, which leaves holes in words.
pub(super) struct Pen {
    canvas: Canvas,
    /// The words drawn so far, by their text, their size and whether they are figures.
    drawn: Vec<(String, u32, bool, Arc<Mask>)>,
    keeps: bool,
}

/// `LARP_PC_OVERLAY_OPT` is not 0.
pub(super) fn keeps() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PC_OVERLAY_OPT").is_ok_and(|v| v.trim() == "0"))
}

impl Pen {
    const ROOM: [u32; 2] = [4096, 512];
    /// So many words are kept (a few hundred bytes to some thousand each); then it begins anew.
    const MOST: usize = 256;

    pub(super) fn new() -> Result<Pen, String> {
        Ok(Pen { canvas: Canvas::new(Self::ROOM.map(|n| n as usize))?, drawn: Vec::new(), keeps: keeps() })
    }

    fn write(&mut self, text: &str, size: f32, figure: bool) -> Arc<Mask> {
        let size = size.round().max(1.0) as u32;
        if !self.keeps {
            return Arc::new(self.draw(text, size, figure));
        }
        if let Some((.., mask)) = self.drawn.iter().find(|d| (d.0.as_str(), d.1, d.2) == (text, size, figure)) {
            return mask.clone();
        }
        let mask = Arc::new(self.draw(text, size, figure));
        if self.drawn.len() >= Self::MOST {
            self.drawn.clear();
        }
        self.drawn.push((text.to_owned(), size, figure, mask.clone()));
        mask
    }

    fn draw(&mut self, text: &str, size: u32, figure: bool) -> Mask {
        let times = (Self::ROOM[1] / (size * 2)).clamp(1, 4);
        let (name, weight) = if figure { ("Bahnschrift SemiBold Condensed\0", FW_SEMIBOLD) } else { ("Verdana\0", FW_NORMAL) };
        let (name, text) = (wide(name), wide(text));
        // (Only the rows that are read below.)
        let rows = if self.keeps { (size * 3 / 2).min(Self::ROOM[1] / times) * times } else { Self::ROOM[1] };
        self.canvas.texels()[..(rows * Self::ROOM[0]) as usize].fill(0);
        let dc = self.canvas.dc();
        // SAFETY: the canvas's own; the letters are made and let go here; texts are as long as is said, or end with a nought.
        let wide = unsafe {
            let (set, precision, clip) = (DEFAULT_CHARSET as u32, OUT_TT_PRECIS as u32, CLIP_DEFAULT_PRECIS as u32);
            let family = u32::from(VARIABLE_PITCH | FF_SWISS);
            let font = CreateFontW(-((size * times) as i32), 0, 0, 0, weight as i32, 0, 0, 0, set, precision, clip, ANTIALIASED_QUALITY as u32, family, name.as_ptr());
            let before = SelectObject(dc, font);
            SetTextColor(dc, 0xff_ffff);
            TextOutW(dc, 0, 0, text.as_ptr(), text.len() as i32);
            let wide = width(dc, &text);
            SelectObject(dc, before);
            DeleteObject(font);
            wide.max(1) as u32
        };
        // (A little room for what reaches beyond the text's own.)
        let [w, h] = [(wide.div_ceil(times) + 4).min(Self::ROOM[0] / times), (size * 3 / 2).min(Self::ROOM[1] / times)];
        let mut sums = vec![0u32; (w * h) as usize];
        for (y, row) in self.canvas.texels().chunks_exact(Self::ROOM[0] as usize).take((h * times) as usize).enumerate() {
            for (x, &t) in row[..(w * times) as usize].iter().enumerate() {
                let covers = (t & 255).max(t >> 8 & 255).max(t >> 16 & 255);
                sums[y / times as usize * w as usize + x / times as usize] += covers;
            }
        }
        // (Thin strokes made smaller look faint: they are lifted a little.)
        let lifted = |sum: u32| ((sum as f32 / (times * times * 255) as f32).powf(0.8) * 255.0).round() as u8;
        Mask { size: [w, h], covers: sums.into_iter().map(lifted).collect() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    fn few() -> Few {
        Few {
            frame: Some(16.7),
            slow: Some(20.0),
            shown: Some(118),
            card: Some(97.0),
            processor: Some(55.4),
            celsius: None,
            card_memory: Some([GB * 84 / 10, 16 * GB]),
            memory: Some(9 * GB),
        }
    }

    fn words(few: &Few, look: &Look) -> String {
        Said::of(few, look).words.into_iter().map(|w| if w.1 == Kind::Line { "|".into() } else { w.0 }).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn it_says_what_is_known() {
        let look = Look::default();
        let mut plain = look.clone();
        plain.detail = false;
        assert_eq!(words(&few(), &look), "60 FPS | FG 118 | 16.7 ms | 1% 50 | GPU 97% | CPU 55% | VRAM 8.4/16.0G | RAM 9.0G");
        assert_eq!(words(&Few { celsius: Some(64), ..few() }, &plain), "60 FPS | FG 118 | GPU 97% 64° | CPU 55% | VRAM 8.4/16.0G");
        assert_eq!(words(&Few::default(), &look), "- FPS");
        let odd = Few { frame: Some(f32::NAN), card: Some(180.0), processor: Some(f32::INFINITY), card_memory: Some([2 * GB, 0]), memory: Some(0), ..Few::default() };
        assert_eq!(words(&odd, &look), "- FPS | GPU 100% | VRAM 2.0G");
        let over = Said::of(&Few { card_memory: Some([17 * GB, 16 * GB]), ..few() }, &look);
        assert!(over.words.iter().any(|(text, kind)| text == "17.0/16.0G" && *kind == Kind::Full));
    }

    #[test]
    fn it_is_one_thin_strip_whose_words_stand_out() {
        let said = Said::of(&few(), &Look::default());
        let mut pen = Pen::new().unwrap();
        let ([w, h], texels) = said.paint(&mut pen, 1080, 1.0, 0.45, &[[0; 3]; 4]);
        assert_eq!((h, texels.len()), (32, (w * h) as usize));
        assert!(w < 1920 / 2, "{w}");
        assert_eq!(texels[0], 115 << 24, "black, multiplied by how much it covers");
        assert!(texels.iter().filter(|&&t| t == u32::MAX).count() > 50, "the figures are white");
        let (large, _) = said.paint(&mut pen, 1080, 2.0, 0.45, &[[0; 3]; 4]);
        assert_eq!(large[1], 64);
    }

    #[test]
    fn a_word_is_drawn_once_and_the_strip_looks_the_same() {
        let look = Look::default();
        let pen = |keeps| Pen { keeps, ..Pen::new().unwrap() };
        let (mut kept, mut anew) = (pen(true), pen(false));
        // (Large before small: nothing of a word may be left under the next one.)
        for (scale, frame) in [(2.5, 16.7), (1.0, 16.7), (1.0, 8.3), (1.0, 16.7), (0.5, 111.0)] {
            let said = Said::of(&Few { frame: Some(frame), ..few() }, &look);
            let of = |pen: &mut Pen| said.paint(pen, 1440, scale, 0.45, look.colours());
            assert!(of(&mut kept) == of(&mut anew), "{scale} {frame}");
        }
        assert!(anew.drawn.is_empty());
        let first = kept.write("VRAM", 14.0, false);
        assert!(Arc::ptr_eq(&first, &kept.write("VRAM", 14.2, false)), "the same height in texels");
        assert!(!Arc::ptr_eq(&first, &kept.write("VRAM", 14.0, true)) && !Arc::ptr_eq(&first, &kept.write("VRAM", 15.0, false)));
        for n in 0..2 * Pen::MOST {
            kept.write(&n.to_string(), 8.0, true);
            assert!(kept.drawn.len() <= Pen::MOST);
        }
    }
}
