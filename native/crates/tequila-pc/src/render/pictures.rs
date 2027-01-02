//! What the window shows, as files (PNG) for whoever asks: the test scenes ([`crate::scene`]).
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use zlib_rs::crc32::crc32;

use super::frames;

/// So many frames later than it was asked for a picture is taken: the ones before are on their way, without what the engine does now.
const LATER: u64 = 3;

struct Wish {
    path: PathBuf,
    /// The first frame it may be of.
    from: u64,
    /// For the game's Photo Mode: in HDR what is brighter than white still differs.
    photo: bool,
    /// For [`super::capture`] and the journal's marks: nobody asks how it went.
    kept: bool,
    /// Of half the size.
    half: bool,
    taken: bool,
    done: Option<Result<(), String>>,
}

static WISHES: Mutex<Vec<Wish>> = Mutex::new(Vec::new());

fn wishes() -> MutexGuard<'static, Vec<Wish>> {
    WISHES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Wants the window's picture as it will be a few frames from now, as the file `path`. Which frame that is. (Asked for the same file again, the wish
/// before is forgotten.)
pub fn want(path: &Path) -> u64 {
    want_from(path, frames::so_far() + LATER, false)
}

/// Wants the next picture the window shows, for the game's Photo Mode: a few frames later the game tells of it.
pub fn want_next(path: &Path) {
    want_from(path, frames::so_far() + 1, true);
}

fn want_from(path: &Path, from: u64, photo: bool) -> u64 {
    wish(Wish { path: path.to_owned(), from, photo, kept: false, half: false, taken: false, done: None });
    from
}

/// Wants frame `n` as the file `path`, of `half` the size or whole, and does not wait for it.
pub(crate) fn keep(path: &Path, n: u64, half: bool) {
    wish(Wish { path: path.to_owned(), from: n, photo: false, kept: true, half, taken: false, done: None });
}

fn wish(wish: Wish) {
    let mut all = wishes();
    all.retain(|w| w.path != wish.path);
    all.push(wish);
}

/// How it went with the picture for `path`: said once, and nothing before the file is written.
pub fn there(path: &Path) -> Option<Result<(), String>> {
    let mut all = wishes();
    let i = all.iter().position(|w| w.path == path && w.done.is_some())?;
    all.remove(i).done
}

/// Whether somebody waits for frame `n`.
pub(super) fn wanted(n: u64) -> bool {
    wishes().iter().any(|w| !w.taken && w.from <= n)
}

/// Whether one of those is a photo.
pub(super) fn photo(n: u64) -> bool {
    wishes().iter().any(|w| w.photo && !w.taken && w.from <= n)
}

/// Frame `n`: `picture` says its size and its texels (red, green, blue), or why there is none of it. It is asked on a thread of its own: working out
/// the colours of a large picture in HDR takes longer than a frame, too.
pub(super) fn give(n: u64, picture: impl FnOnce() -> Result<([u32; 2], Vec<u8>), String> + Send + 'static) {
    let paths: Vec<_> = {
        let mut all = wishes();
        all.iter_mut().filter(|w| !w.taken && w.from <= n).map(|w| (w.taken = true, (w.path.clone(), w.half)).1).collect()
    };
    // (Packing it takes longer than a frame.)
    let write = move || {
        let picture = picture();
        let of = |half: bool| {
            let (size, texels) = picture.as_ref().map_err(Clone::clone)?;
            Ok(if half { halved(*size, texels) } else { png(*size, texels) })
        };
        let files = [false, true].map(|half| paths.iter().any(|p| p.1 == half).then(|| of(half)));
        for (path, half) in paths {
            let Some(file) = &files[usize::from(half)] else { continue };
            let done = file.as_ref().map_err(Clone::clone).and_then(|file| std::fs::write(&path, file).map_err(|e| e.to_string()));
            let mut all = wishes();
            let Some(i) = all.iter().position(|w| w.path == path && w.taken) else { continue };
            if !all[i].kept {
                all[i].done = Some(done);
                continue;
            }
            all.remove(i);
            if let Err(why) = done {
                tracing::warn!("capture: {}: {why}", path.display());
            }
        }
    };
    // (Without a thread nobody hears of it, and who waits gives up by itself.)
    if let Err(e) = std::thread::Builder::new().name("pc-picture".into()).spawn(write) {
        tracing::warn!("PC renderer: a picture of the window: {e}");
    }
}

/// Each second texel of each second row, as a PNG file.
fn halved([width, height]: [u32; 2], texels: &[u8]) -> Vec<u8> {
    let small = [width, height].map(|n| (n / 2).max(1));
    let rows = texels.chunks_exact(3 * width.max(1) as usize).step_by(2).take(small[1] as usize);
    let texels: Vec<u8> = rows.flat_map(|row| row.chunks_exact(3).step_by(2).take(small[0] as usize).flatten().copied()).collect();
    png(small, &texels)
}

/// A picture of eight bits a colour as a PNG file.
pub(crate) fn png([width, height]: [u32; 2], texels: &[u8]) -> Vec<u8> {
    let mut rows = Vec::with_capacity(texels.len() + height as usize);
    for row in texels.chunks_exact(3 * width.max(1) as usize) {
        // (No row is told by the one above it.)
        rows.push(0);
        rows.extend_from_slice(row);
    }
    let mut packed = vec![0; zlib_rs::compress_bound(rows.len())];
    let (packed, _) = zlib_rs::compress_slice(&mut packed, &rows, zlib_rs::DeflateConfig::new(3));
    let head = [&width.to_be_bytes()[..], &height.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    for (name, data) in [(b"IHDR", &head[..]), (b"IDAT", packed), (b"IEND", &[])] {
        file.extend((data.len() as u32).to_be_bytes());
        let from = file.len();
        file.extend(name);
        file.extend(data);
        let sum = crc32(0, &file[from..]);
        file.extend(sum.to_be_bytes());
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_written_for_who_asked_and_told_once() {
        let folder = std::env::temp_dir().join(format!("tequila-pictures-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (one, two, nowhere) = (folder.join("one.png"), folder.join("two.png"), folder.join("no such folder").join("three.png"));
        let from = want(&one);
        assert_eq!((want(&two), want(&nowhere)), (from, from));
        assert!(!wanted(from - 1) && wanted(from) && wanted(from + 9));
        let texels: Vec<u8> = (0..3 * 5 * 4).map(|i| i * 4).collect();
        give(from - 1, || Err("nobody waits for this one".into()));
        let picture = texels.clone();
        give(from + 1, || Ok(([5, 4], picture)));
        assert!(!wanted(from + 9), "it is taken once");
        let wait = |path: &Path| (0..2000).find_map(|_| there(path).or_else(|| (std::thread::sleep(std::time::Duration::from_millis(5)), None).1)).unwrap();
        assert_eq!((wait(&one), wait(&two)), (Ok(()), Ok(())));
        assert!(wait(&nowhere).is_err());
        assert!(there(&one).is_none());
        let file = std::fs::read(&one).unwrap();
        assert_eq!(file, std::fs::read(&two).unwrap());
        // Its parts, each with its sum; the rows are what was given.
        let word = |at: usize| u32::from_be_bytes(file[at..at + 4].try_into().unwrap());
        let (mut at, mut parts) = (8, Vec::new());
        while at < file.len() {
            let len = word(at) as usize;
            assert_eq!(word(at + 8 + len), crc32(0, &file[at + 4..at + 8 + len]));
            parts.push((String::from_utf8_lossy(&file[at + 4..at + 8]).into_owned(), at + 8, len));
            at += 12 + len;
        }
        assert_eq!(parts.iter().map(|p| p.0.as_str()).collect::<Vec<_>>(), ["IHDR", "IDAT", "IEND"]);
        assert_eq!((word(parts[0].1), word(parts[0].1 + 4)), (5, 4));
        let mut rows = vec![0; 1000];
        let (rows, _) = zlib_rs::decompress_slice(&mut rows, &file[parts[1].1..][..parts[1].2], zlib_rs::InflateConfig::default());
        let want: Vec<u8> = texels.chunks(15).flat_map(|row| [&[0], row].concat()).collect();
        assert_eq!(rows, want);
        // A frame there is no picture of.
        let from = want_again(&one);
        give(from, || Err("no such format".into()));
        assert_eq!(wait(&one), Err("no such format".into()));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn half_a_picture_is_each_second_texel() {
        let texels: Vec<u8> = (0..5 * 3).flat_map(|i| [i; 3]).collect();
        assert_eq!(halved([5, 3], &texels), png([2, 1], &[0, 0, 0, 2, 2, 2]));
        assert_eq!(halved([1, 1], &[7; 3]), png([1, 1], &[7; 3]));
    }

    fn want_again(path: &Path) -> u64 {
        want(path);
        want(path)
    }
}
