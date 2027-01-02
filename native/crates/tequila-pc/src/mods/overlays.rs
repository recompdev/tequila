//! `LCP1` patches of enabled mods ([`larp_modman::lcp1`]), laid over what is read of a packed game file. The files on disk stay as they are.
//!
//! The patches are `mods/compat/<id>/patches/*.patch` beside `tequila.exe`, where the launcher puts them. A patch counts as a whole or not at all:
//! every range of it has to find the stock bytes it names, and none may overlap one of a patch taken before. A `disabled.txt` beside `patches`,
//! `all-off.txt`, `LARP_NO_MODS=1`, `LARP_MOD_COMPAT=0` and `LARP_MOD_OVERLAYS=0` turn them off.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use larp_modman::lcp1::{self, Range};
use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

/// The ranges of one game file, by offset, none over another.
pub(crate) type Patches = Arc<[Range]>;
type Table = HashMap<String, Patches>;

static ACTIVE: OnceLock<Table> = OnceLock::new();

/// Before the engine opens its files. `game` is the folder with them.
pub(crate) fn start(game: &Path) {
    if super::LOADED.get().is_none() || larp_modman::env_off() || !super::compat_enabled() {
        return;
    }
    if std::env::var("LARP_MOD_OVERLAYS").is_ok_and(|v| super::asks_off(&v)) {
        return;
    }
    let exe = std::env::current_exe().ok();
    let Some(root) = exe
        .as_deref()
        .and_then(Path::parent)
        .and_then(super::tequilas)
    else {
        return;
    };
    let table = load(root, game);
    if !table.is_empty() {
        let _ = ACTIVE.set(table);
    }
}

/// The texture files that patches would be laid over, without laying any.
pub(crate) fn texture_files(root: &Path, game: &Path) -> Vec<String> {
    let mut files: Vec<String> = load(root, game).into_keys().filter(|file| file.ends_with(".ttpf")).collect();
    files.sort();
    files
}

/// The patches of the file the engine calls `name` (`g:\levels.rpf`).
pub(crate) fn of(name: &str) -> Option<Patches> {
    let table = ACTIVE.get()?;
    table.get(&key(name)?).cloned()
}

fn key(name: &str) -> Option<String> {
    let name = name.replace('\\', "/").to_ascii_lowercase();
    let rest = name.strip_prefix("g:")?;
    let parts: Vec<_> = rest
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    Some(parts.join("/"))
}

/// Puts over `out`, which holds the file's bytes from `at` on, what the patches have for them.
pub(crate) fn apply(ranges: &[Range], at: u64, out: &mut [u8]) {
    let end = at.saturating_add(out.len() as u64);
    for range in &ranges[ranges.partition_point(|range| range.end() <= at)..] {
        if range.offset >= end {
            break;
        }
        let from = at.max(range.offset);
        let n = (end.min(range.end()) - from) as usize;
        out[(from - at) as usize..][..n]
            .copy_from_slice(&range.bytes[(from - range.offset) as usize..][..n]);
    }
}

/// What tells patched bytes `at..at + bytes` from the stock ones, for what is kept of them from one run to the next. 0: they are stock.
pub(crate) fn mark(ranges: &[Range], at: u64, bytes: u64) -> u64 {
    let end = at.saturating_add(bytes);
    let over = ranges[ranges.partition_point(|range| range.end() <= at)..]
        .iter()
        .take_while(|range| range.offset < end);
    over.fold(0, |mark, range| {
        let all = range.offset.to_le_bytes().into_iter().chain(range.new);
        all.fold(mark ^ 0xCBF2_9CE4_8422_2325, |sum: u64, byte| {
            (sum ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
        })
    })
}

pub(super) fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hash = [0; 32];
    // SAFETY: Windows' own handle for SHA-256, the data with its length, and room for the 32 bytes. (The data is a range or a patch file, far below 4 GiB.)
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            data.as_ptr(),
            data.len() as u32,
            hash.as_mut_ptr(),
            hash.len() as u32,
        )
    };
    // (A hash of noughts matches nothing: the patch is then refused.)
    if status != 0 {
        hash = [0; 32];
    }
    hash
}

/// The patch files of the packages that are on, in an order that stays.
fn found(root: &Path) -> Vec<PathBuf> {
    let mods = root.join("mods");
    if larp_modman::is_all_off(&mods) || larp_modman::is_all_off(&root.join("native/mods")) {
        return Vec::new();
    }
    let entries = |dir: &Path| {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect::<Vec<_>>()
    };
    let mut packages = entries(&mods.join("compat"));
    packages.sort();
    let mut files = Vec::new();
    for package in packages {
        if package.join("disabled.txt").exists() {
            continue;
        }
        let mut patches = entries(&package.join("patches"));
        patches.retain(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("patch"))
        });
        patches.sort();
        files.append(&mut patches);
    }
    files
}

fn read_patch(path: &Path) -> Result<Vec<Range>, String> {
    let mut data = Vec::new();
    let file = File::open(path).map_err(|e| e.to_string())?;
    file.take(lcp1::MAX_FILE + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    lcp1::parse(&data, sha256)
}

/// Whether the game's files have the bytes these ranges replace.
fn stock(game: &Path, ranges: &[Range]) -> Result<(), String> {
    let mut open: Option<(&str, File)> = None;
    let mut bytes = Vec::new();
    for range in ranges {
        let wrong = |why: std::io::Error| format!("{} at {:#x}: {why}", range.file, range.offset);
        if open.as_ref().is_none_or(|(name, _)| *name != range.file) {
            open = Some((
                &range.file,
                File::open(game.join(&range.file)).map_err(wrong)?,
            ));
        }
        let Some((_, file)) = open.as_mut() else {
            continue;
        };
        bytes.resize(range.bytes.len(), 0);
        file.seek(SeekFrom::Start(range.offset))
            .and_then(|_| file.read_exact(&mut bytes))
            .map_err(wrong)?;
        if sha256(&bytes) != range.old {
            return Err(format!(
                "{} at {:#x} does not have the bytes it replaces (another game version, or the file was changed)",
                range.file, range.offset
            ));
        }
    }
    Ok(())
}

/// Every patch under `root` that fits the files in `game` and those taken before it.
fn load(root: &Path, game: &Path) -> Table {
    let mut taken: BTreeMap<String, Vec<Range>> = BTreeMap::new();
    let mut sources: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut total = 0;
    for (source, path) in found(root).into_iter().enumerate() {
        let ranges = read_patch(&path).and_then(|ranges| {
            let bytes: usize = ranges.iter().map(|range| range.bytes.len()).sum();
            if total + bytes > lcp1::MAX_TOTAL {
                return Err("the active patches together are too large".into());
            }
            if ranges.iter().any(|new| {
                taken
                    .get(&new.file)
                    .is_some_and(|old| old.iter().any(|old| old.overlaps(new)))
            }) {
                return Err(
                    "it conflicts with a patch of another mod: both replace the same bytes".into(),
                );
            }
            stock(game, &ranges)?;
            total += bytes;
            Ok(ranges)
        });
        match ranges {
            Ok(ranges) => {
                for range in ranges {
                    sources
                        .entry(range.file.clone())
                        .or_default()
                        .insert(source);
                    taken.entry(range.file.clone()).or_default().push(range);
                }
            }
            Err(why) => tracing::warn!("LCP1 patch {} is not applied: {why}", path.display()),
        }
    }
    taken
        .into_iter()
        .map(|(file, mut ranges)| {
            ranges.sort_by_key(|range| range.offset);
            let bytes: usize = ranges.iter().map(|range| range.bytes.len()).sum();
            let sources = sources.get(&file).map_or(0, BTreeSet::len);
            tracing::info!(
                "LCP1 overlay active file={file} ranges={} bytes={bytes} sources={sources}",
                ranges.len()
            );
            (file, ranges.into())
        })
        .collect()
}

#[cfg(test)]
#[path = "overlays_tests.rs"]
pub(crate) mod tests;
