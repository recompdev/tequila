//! The pictures of a frame that the lab wrote down whole (level 5): as PNG files for people, and, of two such frames, how much each picture differs. While the
//! camera stands still, what differs flickers; the first step at which it does is where to look.
//!
//! A sheet is the files `<name>-targets.txt` (a line for each texture), `<name>-list.txt` (each draw and dispatch) and `<name>-tex<id>.bin`: `HTEX`, then width,
//! height, depth, format, bytes of a row and rows as words, then the rows.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// A picture as numbers: up to four channels a texel.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub format: u32,
    pub channels: usize,
    texels: Vec<[f32; 4]>,
}

fn half(h: u16) -> f32 {
    let (sign, exponent, rest) = (if h >> 15 != 0 { -1.0 } else { 1.0 }, i32::from(h >> 10 & 31), f32::from(h & 1023));
    sign * match exponent {
        0 => rest * 2f32.powi(-24),
        31 => return if rest == 0.0 { sign * f32::INFINITY } else { f32::NAN },
        e => (1024.0 + rest) * 2f32.powi(e - 25),
    }
}

/// A float without a sign, of so many bits behind its five of exponent.
fn small(bits: u32, rest: u32) -> f32 {
    let (exponent, own) = ((bits >> rest & 31) as i32, (bits & ((1 << rest) - 1)) as f32);
    let one = (1 << rest) as f32;
    match exponent {
        0 => own / one * 2f32.powi(-14),
        31 => if own == 0.0 { f32::INFINITY } else { f32::NAN },
        e => (1.0 + own / one) * 2f32.powi(e - 15),
    }
}

/// Bytes of a texel, channels, and how to read one. Only what a renderer draws into.
fn reads(format: u32) -> Option<(usize, usize, fn(&[u8]) -> [f32; 4])> {
    fn w(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
    }
    fn s(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([b[at], b[at + 1]])
    }
    let f = |of: fn(&[u8]) -> [f32; 4]| of;
    Some(match format {
        1..=4 => (16, 4, f(|b| [0, 4, 8, 12].map(|at| f32::from_bits(w(b, at))))),
        9 | 10 => (8, 4, f(|b| [0, 2, 4, 6].map(|at| half(s(b, at))))),
        11 | 13 => (8, 4, f(|b| [0, 2, 4, 6].map(|at| f32::from(s(b, at)) / 65535.0))),
        15 | 16 => (8, 2, f(|b| [f32::from_bits(w(b, 0)), f32::from_bits(w(b, 4)), 0.0, 0.0])),
        23 | 24 => (4, 4, f(|b| {
            let n = w(b, 0);
            [n & 1023, n >> 10 & 1023, n >> 20 & 1023, n >> 30].map(|n| n as f32 / 1023.0)
        })),
        26 => (4, 3, f(|b| {
            let n = w(b, 0);
            [small(n & 2047, 6), small(n >> 11 & 2047, 6), small(n >> 22, 5), 0.0]
        })),
        27..=29 => (4, 4, f(|b| [0, 1, 2, 3].map(|at| f32::from(b[at]) / 255.0))),
        87 | 88 | 90 | 91 => (4, 4, f(|b| [2, 1, 0, 3].map(|at| f32::from(b[at]) / 255.0))),
        33 | 34 => (4, 2, f(|b| [half(s(b, 0)), half(s(b, 2)), 0.0, 0.0])),
        35 => (4, 2, f(|b| [f32::from(s(b, 0)) / 65535.0, f32::from(s(b, 2)) / 65535.0, 0.0, 0.0])),
        37 => (4, 2, f(|b| [f32::from(s(b, 0) as i16) / 32767.0, f32::from(s(b, 2) as i16) / 32767.0, 0.0, 0.0])),
        // (Of one with depth and stencil the first plane, the depth, is what was copied.)
        19..=21 | 39..=41 => (4, 1, f(|b| [f32::from_bits(w(b, 0)), 0.0, 0.0, 0.0])),
        44..=46 => (4, 1, f(|b| [(w(b, 0) & 0xff_ffff) as f32 / 16_777_215.0, 0.0, 0.0, 0.0])),
        42 | 43 => (4, 1, f(|b| [w(b, 0) as f32, 0.0, 0.0, 0.0])),
        48 | 49 => (2, 2, f(|b| [f32::from(b[0]) / 255.0, f32::from(b[1]) / 255.0, 0.0, 0.0])),
        53 | 54 => (2, 1, f(|b| [half(s(b, 0)), 0.0, 0.0, 0.0])),
        55 | 56 => (2, 1, f(|b| [f32::from(s(b, 0)) / 65535.0, 0.0, 0.0, 0.0])),
        57 => (2, 1, f(|b| [f32::from(s(b, 0)), 0.0, 0.0, 0.0])),
        60 | 61 => (1, 1, f(|b| [f32::from(b[0]) / 255.0, 0.0, 0.0, 0.0])),
        62 => (1, 1, f(|b| [f32::from(b[0]), 0.0, 0.0, 0.0])),
        _ => return None,
    })
}

impl Picture {
    pub fn read(bytes: &[u8]) -> Result<Picture, String> {
        let word = |n: usize| bytes.get(4 + n * 4..8 + n * 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        let [Some(width), Some(height), Some(_), Some(format), Some(row), Some(rows)] = std::array::from_fn(word) else { return Err("it is too short".into()) };
        if !bytes.starts_with(b"HTEX") {
            return Err("it is no picture of a sheet".into());
        }
        let (each, channels, read) = reads(format).ok_or_else(|| format!("format {format} is not read"))?;
        let (width, height, row) = (width as usize, height as usize, row as usize);
        if width == 0 || row < width * each || (rows as usize) < height || bytes.len() < 28 + row * height {
            return Err("it is not whole".into());
        }
        let texels = (0..height).flat_map(|y| bytes[28 + y * row..][..width * each].chunks_exact(each)).map(read).collect();
        Ok(Picture { width, height, format, channels, texels })
    }

    /// What is white in a picture of it: so that one texel in a hundred is brighter. (Many are light without an end.)
    fn white(&self) -> f32 {
        let mut all: Vec<f32> = self.texels.iter().step_by(7).map(|t| t[..self.channels.min(3)].iter().fold(0f32, |m, v| if v.is_finite() { m.max(v.abs()) } else { m })).collect();
        all.sort_by(f32::total_cmp);
        let bright = all.get(all.len() * 99 / 100).copied().unwrap_or(1.0);
        if bright > 0.0 { bright } else { 1.0 }
    }

    /// Red, green and blue of each texel, for people.
    fn shown(&self) -> Vec<u8> {
        let white = self.white();
        let to = |v: f32| ((v.abs() / white).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
        self.texels.iter().flat_map(|t| if self.channels == 1 { [to(t[0]); 3] } else { [to(t[0]), to(t[1]), to(t[2])] }).collect()
    }

    /// How much each texel differs from the other picture's, as a share of what is white in both, the largest channel. None: they are not alike.
    pub fn differs(&self, other: &Picture) -> Option<Vec<f32>> {
        if (self.width, self.height, self.format) != (other.width, other.height, other.format) {
            return None;
        }
        let white = self.white().max(other.white());
        let of = |(a, b): (&[f32; 4], &[f32; 4])| (0..self.channels).map(|c| (a[c] - b[c]).abs()).filter(|d| d.is_finite()).fold(0f32, f32::max) / white;
        Some(self.texels.iter().zip(&other.texels).map(of).collect())
    }
}

/// A PNG of `channels` bytes a texel (1 or 3). Not pressed together: this crate needs nobody for that.
pub fn png(width: usize, height: usize, channels: usize, texels: &[u8]) -> Vec<u8> {
    let table: Vec<u32> = (0..256u32).map(|n| (0..8).fold(n, |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ c >> 1 } else { c >> 1 })).collect();
    let sum = |bytes: &[u8]| !bytes.iter().fold(u32::MAX, |c, &b| table[((c ^ u32::from(b)) & 255) as usize] ^ c >> 8);
    let mut raw = Vec::with_capacity(texels.len() + height);
    for row in texels.chunks_exact((width * channels).max(1)) {
        raw.push(0);
        raw.extend(row);
    }
    let mut data = vec![0x78, 1];
    let blocks = raw.chunks(65535).count();
    for (i, block) in raw.chunks(65535).enumerate() {
        data.push(u8::from(i + 1 == blocks));
        data.extend((block.len() as u16).to_le_bytes());
        data.extend((!(block.len() as u16)).to_le_bytes());
        data.extend(block);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), &n| {
        let a = (a + u32::from(n)) % 65521;
        (a, (b + a) % 65521)
    });
    data.extend((b << 16 | a).to_be_bytes());
    let mut to = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = Vec::new();
    head.extend((width as u32).to_be_bytes());
    head.extend((height as u32).to_be_bytes());
    head.extend([8, if channels == 1 { 0 } else { 2 }, 0, 0, 0]);
    for (kind, body) in [(b"IHDR", head), (b"IDAT", data), (b"IEND", Vec::new())] {
        to.extend((body.len() as u32).to_be_bytes());
        let own = [&kind[..], &body].concat();
        to.extend(&own);
        to.extend(sum(&own).to_be_bytes());
    }
    to
}

/// The whole pictures of the sheet whose files begin with `sheet`, by the number of their texture.
fn whole(sheet: &Path) -> Result<BTreeMap<u32, PathBuf>, String> {
    let name = sheet.file_name().and_then(|n| n.to_str()).ok_or("this is no name of a sheet")?;
    let folder = sheet.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let files = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?.flatten().map(|e| e.path());
    let own = |path: PathBuf| {
        let id = path.file_name()?.to_str()?.strip_prefix(name)?.strip_prefix("-tex")?.strip_suffix(".bin")?.parse().ok()?;
        Some((id, path))
    };
    Ok(files.filter_map(own).collect())
}

fn read(path: &Path) -> Result<Picture, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Picture::read(&bytes).map_err(|why| format!("{}: {why}", path.display()))
}

/// Who wrote each texture last: how manieth of the list's lines that is, and its programs.
fn writers(list: &str, name: &dyn Fn(&str) -> Option<String>) -> BTreeMap<u32, (usize, String)> {
    let mut last = BTreeMap::new();
    for (n, line) in list.lines().enumerate() {
        // (`TO [tex60:Depth ..]` are a draw's targets, `u1.4=tex496` is what a program can write. `LEFT` lines, at the end, say what is in each.)
        let targets = line.split_once("TO [").and_then(|(_, rest)| Some(rest.split_once(']')?.0)).unwrap_or("").split(' ').map(|to| (true, to));
        let written = line.split(' ').filter(|word| word.starts_with('u')).filter_map(|word| Some((false, word.split_once('=')?.1)));
        let mut by = None;
        for (target, to) in targets.chain(written) {
            let (to, how) = to.split_once(':').unwrap_or((to, ""));
            if target && how == "DepthRead" {
                continue;
            }
            let Some(id) = to.strip_prefix("tex").and_then(|id| id.parse::<u32>().ok()) else { continue };
            let by = by.get_or_insert_with(|| {
                let programs = programs(line.split(' '));
                if programs.is_empty() { "a clear or a copy".to_owned() } else { name(&programs).unwrap_or(programs) }
            });
            last.insert(id, (n, by.clone()));
        }
    }
    last
}

/// Those of these words that say a program's number, in an order of their own.
pub fn programs<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let mut own: Vec<&str> = words.filter(|word| ["cs=", "ms=", "vs=", "ps="].iter().any(|stage| word.starts_with(stage))).collect();
    own.sort_unstable();
    own.join(" ")
}

/// PNG files beside a sheet's own, and in words what they are. With `other`, a second sheet, also how much each picture differs, those that do most first.
/// `name`: what the game calls such [`programs`].
pub fn tell(sheet: &Path, other: Option<&Path>, name: &dyn Fn(&str) -> Option<String>) -> Result<String, String> {
    let (own, others) = (whole(sheet)?, other.map(whole).transpose()?.unwrap_or_default());
    if own.is_empty() {
        return Err(format!("there is no whole picture whose name begins with {}", sheet.display()));
    }
    let beside = |end: &str| sheet.with_file_name(format!("{}{end}", sheet.file_name().and_then(|n| n.to_str()).unwrap_or("sheet")));
    let writers = writers(&std::fs::read_to_string(beside("-list.txt")).unwrap_or_default(), name);
    let mut rows = Vec::new();
    let mut text = String::new();
    for (id, path) in &own {
        let picture = match read(path) {
            Ok(picture) => picture,
            Err(why) => {
                let _ = writeln!(text, "tex{id}: {why}");
                continue;
            }
        };
        let to = path.with_extension("png");
        std::fs::write(&to, png(picture.width, picture.height, 3, &picture.shown())).map_err(|e| format!("{}: {e}", to.display()))?;
        let mut differs = None;
        if let Some(all) = others.get(id).and_then(|path| read(path).ok()).and_then(|other| picture.differs(&other)) {
            let share = all.iter().filter(|d| **d > 0.02).count() as f64 / all.len().max(1) as f64;
            let mean = all.iter().map(|d| f64::from(d.min(1.0))).sum::<f64>() / all.len().max(1) as f64;
            differs = Some((mean, share));
            let shown: Vec<u8> = all.iter().map(|d| (d.clamp(0.0, 0.25) * 1020.0) as u8).collect();
            let to = beside(&format!("-differs{id}.png"));
            std::fs::write(&to, png(picture.width, picture.height, 1, &shown)).map_err(|e| format!("{}: {e}", to.display()))?;
        }
        rows.push((*id, picture.width, picture.height, picture.format, differs));
    }
    rows.sort_by(|a, b| b.4.map_or(-1.0, |d| d.0).total_cmp(&a.4.map_or(-1.0, |d| d.0)).then(a.0.cmp(&b.0)));
    let _ = writeln!(text, "{} pictures of {}.", rows.len(), sheet.display());
    if other.is_some() {
        text += "How much each differs from the second frame: on average, and the share of its texels that differ by more than a fiftieth of white. While the camera stood still and nothing moved, that is flicker.\n";
    }
    for (id, width, height, format, differs) in rows {
        let differs = differs.map_or(String::new(), |(mean, share)| format!("{:6.2} % {:5.1} %  ", mean * 100.0, share * 100.0));
        let last = writers.get(&id).map_or_else(String::new, |(n, by)| format!("last written in line {}, by {by}", n + 1));
        let _ = writeln!(text, "  {differs}tex{id} {width}x{height} format {format}  {last}");
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn htex(format: u32, width: u32, height: u32, row: u32, texels: &[u8]) -> Vec<u8> {
        let mut file = b"HTEX".to_vec();
        [width, height, 1, format, row, height].iter().for_each(|n| file.extend(n.to_le_bytes()));
        file.extend(texels);
        file
    }

    #[test]
    fn texels_of_every_sort_are_read() {
        assert_eq!([half(0x3C00), half(0xC000), half(0), half(1)], [1.0, -2.0, 0.0, 2f32.powi(-24)]);
        assert_eq!([small(15 << 6, 6), small(16 << 5 | 16, 5)], [1.0, 3.0]);
        let one = |format, texel: &[u8]| Picture::read(&htex(format, 1, 1, texel.len() as u32, texel)).unwrap().texels[0];
        assert_eq!(one(28, &[255, 0, 51, 255]), [1.0, 0.0, 0.2, 1.0]);
        assert_eq!(one(10, &[0, 0x3C, 0, 0x40, 0, 0, 0, 0x3C]), [1.0, 2.0, 0.0, 1.0]);
        assert_eq!(one(41, &2.5f32.to_le_bytes())[0], 2.5);
        assert_eq!(one(26, &(15u32 << 6 | 15 << 17 | 15 << 27).to_le_bytes()), [1.0, 1.0, 1.0, 0.0]);
        assert!(Picture::read(&htex(98, 1, 1, 16, &[0; 16])).is_err() && Picture::read(b"HTEX").is_err() && Picture::read(&htex(28, 2, 2, 8, &[0; 8])).is_err());
    }

    #[test]
    fn what_differs_is_told_first() {
        let folder = std::env::temp_dir().join(format!("tequila-sheets-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let write = |name: &str, texels: &[u8]| std::fs::write(folder.join(name), htex(28, 2, 1, 8, texels)).unwrap();
        write("m-1a-tex7.bin", &[255; 8]);
        write("m-1b-tex7.bin", &[255; 8]);
        write("m-1a-tex9.bin", &[255; 8]);
        write("m-1b-tex9.bin", &[255, 255, 255, 255, 0, 255, 255, 255]);
        std::fs::write(folder.join("m-1a-list.txt"), "1.1 C 1 cs=aa dispatch 1 t0.1=tex9 u0.1=tex71\n1.2 G 1 ms=bb ps=cc mesh TO [tex9:Target tex7:DepthRead] t0.1=tex7\n1.3 LEFT tex9: least\n").unwrap();
        let text = tell(&folder.join("m-1a"), Some(&folder.join("m-1b")), &|by| (by == "ms=bb ps=cc").then(|| "PS_A".into())).unwrap();
        let (nine, seven) = (text.find(" 50.00 %  50.0 %  tex9 2x1 format 28  last written in line 2, by PS_A").expect(&text), text.find("  0.00 %   0.0 %  tex7").expect(&text));
        assert!(nine < seven, "{text}");
        assert!(std::fs::read(folder.join("m-1a-tex9.png")).unwrap().starts_with(b"\x89PNG") && folder.join("m-1a-differs9.png").exists());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_png_is_whole() {
        let file = png(1, 1, 1, &[0]);
        assert_eq!(&file[8..33], [0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0, 0x3A, 0x7E, 0x9B, 0x55]);
        assert_eq!(&file[file.len() - 12..], [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82]);
    }
}
