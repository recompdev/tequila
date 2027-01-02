//! The game's texture files (`.ttpf`) as such: what is in their directory, and a name for each that is the same whoever opens it.
//!
//! Such a file is a packed one (`RDS5`, [`super::files`]) whose first block is a directory (`ETPF`): sixteen bytes, the last twelve of which begin
//! with the version and the number of textures; for each texture two words that say what it is and on which page it begins; and for each the hash of
//! its name. The engine numbers textures by their place there.
//!
//! The engine itself knows a file by a hash of its own path for it, which depends on how it has mounted the part of the game the file belongs to. So
//! the Fast-Stream Cache names a file by how long it is, when it was last written, where each of its blocks lies, and its directory. No other file of
//! the game's has the same, and one that was updated, or changed or put there by a mod, has another. (A copy of the game keeps the time.)
//!
//! How the directory is read is from EngineHook (`crates/enginehook-adapter/src/dstorage/texture_store/ttpf.rs`, `SavageCore/EngineHook`,
//! GPL-3.0-or-later); see `ATTRIBUTION.md`.

use std::collections::BTreeMap;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

use super::files::{File, GameFile};
use super::reads::{Direct, Packing};

/// A texture file's name of ours.
pub(crate) type PoolId = [u8; 32];

const DIRECTORY: &[u8; 4] = b"ETPF";
/// In byte 5 of the directory: the textures' names follow.
const NAMED: u8 = 2;
/// More than any file of the game's has: the engine counts the textures of a file in 16 bits.
const MOST: usize = 0xFFFF;
/// Places in what is unpacked are counted by so many bytes.
pub(crate) const PAGE: u64 = 4096;

/// A texture as the directory has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// What it is ([`crate::render::gdeflate_prebuild`]), and behind that its first page.
    pub(crate) words: [u64; 2],
    /// The hash of its name.
    pub(crate) name: u64,
}

impl Entry {
    /// Where its bytes begin in what is unpacked.
    pub(crate) fn at(&self) -> u64 {
        (self.words[1] & 0x1F_FFFF) * PAGE
    }
}

/// The files the engine has opened, by where its object of each is, and their names.
static OPENED: RwLock<BTreeMap<usize, PoolId>> = RwLock::new(BTreeMap::new());

/// The engine has opened a file. (Only while the cache is on.)
pub(super) fn opened(file: &'static GameFile) {
    if !file.file().name.ends_with(".ttpf") {
        return;
    }
    match directory(file) {
        Ok((id, _)) => _ = OPENED.write().unwrap_or_else(PoisonError::into_inner).insert(std::ptr::from_ref(file) as usize, id),
        Err(why) => tracing::warn!("files: {} has no directory the Fast-Stream Cache knows it by: {why}", file.file().name),
    }
}

/// The name of the file the engine has this object of. (Nothing is read there: it need not be one.)
pub(crate) fn of(file: usize) -> Option<PoolId> {
    OPENED.read().unwrap_or_else(PoisonError::into_inner).get(&file).copied()
}

/// What stands at the beginning of a file: its name, and its textures.
fn directory(file: &GameFile) -> Result<(PoolId, Vec<Entry>), String> {
    let mut by = Direct::new()?;
    let mut read = |at: u64, bytes: usize| -> Result<Vec<u8>, String> {
        let mut out = vec![0; bytes];
        for part in file.reads(at, 0, bytes as u64).ok_or("its directory is not all there")? {
            if part.packing != Packing::None {
                return Err("its directory is packed".into());
            }
            by.read(&part, &mut out[part.to..][..part.bytes as usize])?;
        }
        Ok(out)
    };
    let start = read(0, 16)?;
    let count = u32::from_le_bytes(start[8..12].try_into().unwrap_or_default()) as usize;
    if !start.starts_with(DIRECTORY) || start[5] & NAMED == 0 || count > MOST {
        return Err("it does not begin with one".into());
    }
    let all = read(0, 16 + 24 * count)?;
    let (words, names) = all[16..].split_at(16 * count);
    let long = |bytes: &[u8]| u64::from_le_bytes(bytes.try_into().unwrap_or_default());
    let mut entries: Vec<Entry> =
        words.chunks_exact(16).zip(names.chunks_exact(8)).map(|(w, name)| Entry { words: [long(&w[..8]), long(&w[8..])], name: long(name) }).collect();
    // As the engine sorts them (0x145513DC0): by name, those of the same name by two bits of the first word. (They are in that order already.)
    entries.sort_by_key(|e| (e.name, e.words[0] >> 56 & 3));

    let mut hasher = blake3::Hasher::new();
    hasher.update(b"Tequila texture file v1");
    hasher.update(&file.file().bytes.to_le_bytes());
    hasher.update(&file.file().time.to_le_bytes());
    file.hash_head(&mut hasher);
    hasher.update(&all);
    Ok((*hasher.finalize().as_bytes(), entries))
}

/// A texture file opened without the engine, for the work before play.
pub(crate) struct Pool {
    pub(crate) name: String,
    pub(crate) id: PoolId,
    pub(crate) entries: Vec<Entry>,
    file: &'static GameFile,
}

impl Pool {
    /// `path` is that of a file in the game's folder `game`. The file stays open until the process ends, as the engine's do.
    pub(crate) fn open(game: &Path, path: &Path) -> Result<Pool, String> {
        let name = path.strip_prefix(game).unwrap_or(path).to_string_lossy().replace('/', "\\").to_lowercase();
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let file = File::open(&wide, &format!("g:\\{name}")).and_then(GameFile::new).map_err(|e| format!("{name}: {e}"))?;
        let file: &'static GameFile = Box::leak(Box::new(file));
        let (id, entries) = directory(file).map_err(|why| format!("{name}: {why}"))?;
        Ok(Pool { name, id, entries, file })
    }

    /// At least `bytes` of what is unpacked, from `at` on, into `out`: also what is packed together with the last of them.
    pub(crate) fn read(&self, at: u64, bytes: u64, out: &mut Vec<u8>, by: &mut Unpacker) -> Result<(), String> {
        let whole = self.file.whole(at, bytes).ok_or("it reaches past the end of its file")?;
        out.clear();
        out.try_reserve(whole as usize).map_err(|_| "the PC has no memory left for it")?;
        out.resize(whole as usize, 0);
        for part in self.file.reads(at, 0, whole).ok_or("its blocks do not begin where it does")? {
            by.0.read(&part, &mut out[part.to..][..part.bytes as usize])?;
        }
        Ok(())
    }
}

/// What a thread unpacks textures with.
pub(crate) struct Unpacker(Direct);

impl Unpacker {
    pub(crate) fn new() -> Result<Unpacker, String> {
        Direct::new().map(Unpacker)
    }
}

/// Every texture file in the game's folder, by path. Links are not followed.
pub(crate) fn files(game: &Path) -> Vec<PathBuf> {
    let (mut found, mut folders) = (Vec::new(), vec![game.to_path_buf()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => folders.push(path),
                Ok(kind) if kind.is_file() && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ttpf")) => found.push(path),
                _ => {}
            }
        }
    }
    found.sort();
    found
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A texture file of these textures, each with the bytes of what it unpacks to, kept as they are.
    pub(crate) fn made(textures: &[(u64, u64, u64, &[u8])]) -> Vec<u8> {
        let pages = |bytes: usize| (bytes as u64).div_ceil(PAGE);
        let head = 16 + 24 * textures.len();
        let mut first = pages(head);
        let (mut words, mut names, mut blocks) = (Vec::new(), Vec::new(), vec![(0, head)]);
        for &(what, more, name, bytes) in textures {
            words.extend(what.to_le_bytes());
            words.extend((more | first).to_le_bytes());
            names.extend(name.to_le_bytes());
            blocks.push((first, bytes.len()));
            first += pages(bytes.len());
        }
        let mut directory = DIRECTORY.to_vec();
        directory.extend([0x7A, NAMED, 0, 0]);
        directory.extend((textures.len() as u32).to_le_bytes());
        directory.extend([0; 4]);
        directory.extend(words);
        directory.extend(names);

        let table = 16 + 8 * (blocks.len() + 1) + 16;
        let mut place = (table as u64).next_multiple_of(PAGE);
        let mut file = b"RDS5".to_vec();
        file.extend((blocks.len() as u32 + 1).to_le_bytes());
        file.extend((first * PAGE).to_le_bytes());
        for &(page, bytes) in &blocks {
            file.extend((page << 30 | place / 256).to_le_bytes());
            place += pages(bytes) * PAGE;
        }
        file.extend((first << 30 | place / 256).to_le_bytes());
        for bytes in std::iter::once(&directory[..]).chain(textures.iter().map(|t| t.3)) {
            file.resize(file.len().next_multiple_of(PAGE as usize), 0);
            file.extend(bytes);
        }
        file.resize(place as usize, 0);
        file
    }

    /// The engine's object of a file, once it has opened it.
    pub(crate) fn opened_by_the_engine(path: &Path) -> usize {
        let file = super::super::files::tests::open_at(path);
        opened(file);
        std::ptr::from_ref(file) as usize
    }

    #[test]
    fn a_file_is_known_by_what_is_in_it_and_not_by_where_it_lies() {
        let temp = std::env::temp_dir().join(format!("tequila-pools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&temp);
        let (a, b) = (vec![7u8; 8192], vec![9u8; 4096]);
        let put = |name: &str, textures: &[(u64, u64, u64, &[u8])]| {
            let path = temp.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, made(textures)).unwrap();
            path
        };
        let stock = put("data/ttdb/a.ttpf", &[(1, 0, 10, &a), (2, 0, 20, &b)]);
        let moved = temp.join("pack/story000/data/ttdb/B.TTPF");
        std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
        std::fs::copy(&stock, &moved).unwrap();
        let other = put("data/ttdb/c.ttpf", &[(1, 0, 10, &a), (2, 0, 21, &b)]);
        std::fs::write(temp.join("data/ttdb/notes.txt"), b"x").unwrap();
        assert_eq!(files(&temp), [stock.clone(), other.clone(), moved.clone()]);
        let open = |path| Pool::open(&temp, path).unwrap();
        let (one, same, another) = (open(&stock), open(&moved), open(&other));
        assert_eq!(one.name, "data\\ttdb\\a.ttpf");
        assert_eq!(one.id, same.id);
        assert_ne!(one.id, another.id);
        // Other bytes in the same places, as a tool may write them over the file.
        let over = std::fs::OpenOptions::new().write(true).open(&moved).unwrap();
        over.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(2)).unwrap();
        drop(over);
        assert_ne!(open(&moved).id, one.id);

        // The engine's object of the file leads to the same name.
        let file = super::super::files::tests::open_at(&stock);
        assert_eq!(of(std::ptr::from_ref(file) as usize), None);
        opened(file);
        assert_eq!(of(std::ptr::from_ref(file) as usize), Some(one.id));
        assert_eq!(of(0), None);

        let (mut out, mut by) = (Vec::new(), Unpacker::new().unwrap());
        one.read(one.entries[0].at(), 5000, &mut out, &mut by).unwrap();
        assert_eq!(out, a[..5000]);
        one.read(one.entries[1].at(), 4096, &mut out, &mut by).unwrap();
        assert_eq!(out, b);
        assert!(one.read(one.entries[1].at(), 4097, &mut out, &mut by).is_err());
        std::fs::write(&stock, b"RDS5").unwrap();
        assert!(Pool::open(&temp, &stock).is_err());
        drop(std::fs::remove_dir_all(&temp));
    }
}
