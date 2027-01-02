// SPDX-License-Identifier: GPL-3.0-or-later
//! Admission for both reads and writes of the optional GDeflate store.
//!
//! Call [open] once per source, after live storage providers have had first
//! refusal (system/reads.rs). Keep the result with the file. Use [Source::namespace]
//! for the complete stored entry, before splitting it into pieces or mips.
//! None at either step means no lookup, prefetch, encoding or insertion.
//! LARP_PC_GDEFLATE_MOD_GUARD=0 disables admission, never mod protection.
//!
//! The launcher's or-io planner converts RPF9 members (including nested
//! `hash_<name64>` paths) to absolute LCP1 ranges. The patches retain no name64.
//! The accepted range table is authoritative. Without the whole entry's
//! physical extent we must exclude the entire touched archive.

use crate::mods::{self, overlays::Patches};
use larp_modman::{self as manager, lcp1};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static ACTIVE: OnceLock<Guard> = OnceLock::new();

#[derive(Default)]
struct Guard {
    loose: BTreeSet<String>,
    archives: BTreeMap<String, Patches>,
    watch_data: bool,
    textures: bool,
    order: [u8; 32],
}

/// Resolved at open, with no file-system work or path allocation per entry.
pub struct Source {
    ranges: Option<Patches>,
    order: [u8; 32],
}

impl Source {
    /// Mix this digest into the cache identity on both sides of the store.
    /// Supply None for a hash-only key, or a half-open range in the outer
    /// archive's stored bytes (never an offset within a decoded chunk).
    pub fn namespace(&self, entry: Option<Range<u64>>) -> Option<[u8; 32]> {
        if entry.as_ref().is_some_and(Range::is_empty) {
            return None;
        }
        if let Some(ranges) = &self.ranges {
            let entry = entry?;
            let first = ranges.partition_point(|p| p.end() <= entry.start);
            if ranges.get(first).is_some_and(|p| p.offset < entry.end) {
                return None;
            }
        }
        Some(self.order)
    }
}

/// Whether streamed `.ttpf` textures are clean to read/write in the Fast-Stream Cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextureGuard {
    /// No active texture mods affect `.ttpf` pools; mix this mod-order digest into every cache key.
    Clean([u8; 32]),
    /// Fail closed: guard inactive, VISE/DGTX/storage client active, or a `.ttpf` file is replaced/overlaid.
    Blocked,
}

impl Guard {
    fn texture_state(&self, storage_client: bool, modded_ttpf: bool) -> TextureGuard {
        if self.textures
            || storage_client
            || modded_ttpf
            || self.loose.iter().any(|k| k.ends_with(".ttpf"))
            || self.archives.keys().any(|k| k.ends_with(".ttpf"))
        {
            TextureGuard::Blocked
        } else {
            TextureGuard::Clean(self.order)
        }
    }
}

/// Live admission check for `.ttpf` textures in the Fast-Stream Cache.
/// Fails closed if `start()` did not succeed or if any texture mod is active.
pub(crate) fn texture_state() -> TextureGuard {
    let Some(guard) = ACTIVE.get() else {
        return TextureGuard::Blocked;
    };
    guard.texture_state(crate::system::storage::client_connected(), crate::system::has_modded_ttpf())
}

/// A title file name, before hashing. A host path (including a profile's
/// redirected file), unknown drive or unresolved source is never stock.
pub fn open(name: &str) -> Option<Source> {
    ACTIVE.get()?.source(name, mods::overlays::of)
}

fn key(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with(['/', '\\']) {
        return None;
    }
    let path = lower.strip_prefix("xg:").or_else(|| lower.strip_prefix("g:")).unwrap_or(&lower);
    let mut key = String::new();
    for part in path.split(['/', '\\']) {
        if matches!(part, "" | ".") {
            continue;
        }
        if part.ends_with(['.', ' ']) || part.contains([':', '\0', '?', '*']) {
            return None;
        }
        if !key.is_empty() {
            key.push('/');
        }
        key.push_str(part);
    }
    (!key.is_empty()).then_some(key)
}

impl Guard {
    fn source(&self, name: &str, overlay: impl FnOnce(&str) -> Option<Patches>) -> Option<Source> {
        let key = key(name)?;
        // Nested members are relative to the first, disk-backed archive.
        let root = key.split_once(".rpf/").map_or(key.as_str(), |(prefix, _)| &key[..prefix.len() + 4]);
        // A raw member hash on its own cannot identify its archive.
        if !root.ends_with(".rpf")
            && key
                .rsplit('/')
                .next()?
                .strip_prefix("hash_")
                .is_some_and(|hex| hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return None;
        }
        if self.loose.contains(&key)
            || self.loose.contains(root)
            || (self.watch_data && root.rsplit('/').next() == Some("data.rpf"))
            || (self.textures && root.ends_with(".ttpf"))
        {
            return None;
        }
        let ranges = if root.ends_with(".rpf") {
            // Even if a package disappeared after overlays::start, its accepted
            // patches stay live. Never treat a missing discovery hint as proof.
            self.archives.get(root).cloned().or_else(|| overlay(&format!("g:/{root}")))
        } else {
            None
        };
        Some(Source { ranges, order: self.order })
    }
}

pub(super) fn start() {
    if !std::env::var("LARP_PC_GDEFLATE_CACHE").is_ok_and(|v| v.trim() == "1") || !super::enabled("LARP_PC_GDEFLATE_MOD_GUARD") {
        return;
    }
    match snapshot() {
        Ok(guard) => {
            tracing::info!(
                loose = guard.loose.len(),
                archives = guard.archives.len(),
                "GDeflate mod guard ready"
            );
            let _ = ACTIVE.set(guard);
        }
        Err(why) => tracing::warn!("GDeflate cache bypassed: cannot index active mods: {why}"),
    }
}

// Frame variable-length fields, including paths, so different orders cannot
// become the same input by moving a boundary between adjacent names.
fn field(hash: &mut blake3::Hasher, bytes: &[u8]) {
    hash.update(&(bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
}

fn module_order(hash: &mut blake3::Hasher, dirs: &[PathBuf], loaded: impl Fn(&str) -> bool) -> io::Result<()> {
    let mut seen = BTreeSet::new();
    for dir in dirs {
        let mut files = manager::mod_files(dir)?;
        manager::apply_order(&manager::read_order(dir), &mut files);
        for file in files {
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or(io::ErrorKind::InvalidData)?
                .to_ascii_lowercase();
            if seen.insert(name.clone()) && loaded(&name) {
                field(hash, b"module");
                field(hash, dir.as_os_str().as_encoded_bytes());
                field(hash, name.as_bytes());
                let meta = file.metadata()?;
                hash.update(&meta.len().to_le_bytes());
                hash.update(&meta.last_write_time().to_le_bytes());
            }
        }
    }
    Ok(())
}

fn entries(dir: &Path) -> io::Result<Vec<fs::DirEntry>> {
    match fs::read_dir(dir) {
        Ok(items) => items.collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn replacements(base: &Path, loose: &mut BTreeSet<String>, resolves: impl Fn(&str) -> bool) -> io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    let mut pending = vec![base.to_owned()];
    while let Some(dir) = pending.pop() {
        // Never walk through junctions or symlink cycles. If the index cannot
        // cover a profile, leave the cache closed for this session.
        match fs::symlink_metadata(&dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Ok(meta) if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 => {}
            Ok(_) => return Err(io::ErrorKind::InvalidData.into()),
            Err(e) => return Err(e),
        }
        for entry in entries(&dir)? {
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                return Err(io::ErrorKind::InvalidData.into());
            } else if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                let relative = path.strip_prefix(base).map_err(|_| io::ErrorKind::InvalidData)?;
                if let Some(name) = relative.to_str().and_then(key)
                    && resolves(&format!("g:/{name}"))
                {
                    loose.insert(name);
                }
            }
        }
    }
    Ok(())
}

// Read only LCP1 names, skipping both checksums and the (potentially 64 MiB)
// payload. This discovers candidate keys; only overlays::of admits ranges.
// A malformed patch cannot add a key or supply offsets to the cache.
fn candidates(mut patch: impl Read + Seek, names: &mut BTreeSet<String>) -> io::Result<()> {
    let mut header = [0; 8];
    patch.read_exact(&mut header)?;
    let count = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
    if !header.starts_with(lcp1::MAGIC) || count > lcp1::MAX_RANGES {
        return Ok(());
    }
    let mut name = [0; 260]; // LCP1's maximum game path, in bytes
    for _ in 0..count {
        let mut len = [0; 2];
        patch.read_exact(&mut len)?;
        let Some(path) = name.get_mut(..usize::from(u16::from_le_bytes(len))) else {
            break;
        };
        patch.read_exact(path)?;
        if let Some(name) = std::str::from_utf8(path).ok().and_then(lcp1::game_path) {
            names.insert(name);
        }
        let mut record = [0; 12];
        patch.read_exact(&mut record)?;
        let size = u32::from_le_bytes([record[8], record[9], record[10], record[11]]);
        if size as usize > lcp1::MAX_RANGE {
            break;
        }
        patch.seek(SeekFrom::Current(64 + i64::from(size)))?;
    }
    Ok(())
}

fn archives(compat: &Path, overlay: impl Fn(&str) -> Option<Patches>) -> io::Result<BTreeMap<String, Patches>> {
    let mut names = BTreeSet::new();
    for entry in entries(compat)? {
        if !entry.file_type()?.is_dir() || entry.path().join("disabled.txt").exists() {
            continue;
        }
        for patch in entries(&entry.path().join("patches"))? {
            let path = patch.path();
            if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("patch")) && patch.file_type()?.is_file() {
                // Discovery is optional; source() consults the live table on a miss.
                if let Ok(file) = fs::File::open(path) {
                    let _ = candidates(file, &mut names);
                }
            }
        }
    }
    Ok(names
        .into_iter()
        .filter_map(|key| overlay(&format!("g:/{key}")).map(|ranges| (key, ranges)))
        .collect())
}

/// Whether the texture plugin (`loaded`) changes any. It comes with VISE and loads for every player of a VISE mod, and without texture files it stands
/// by. What it can change goes through the storage client, which connects before the guard looks or never ([`crate::system::storage::connect`]),
/// or is a loose file that Native itself puts into the pool.
fn textures_replaced(loaded: bool, client: impl FnOnce() -> bool, loose: impl FnOnce() -> bool) -> bool {
    loaded && (client() || loose())
}

fn snapshot() -> io::Result<Guard> {
    let exe = std::env::current_exe()?;
    let program = exe.parent().ok_or(io::ErrorKind::InvalidData)?;
    let root = if program.file_name().is_some_and(|n| n.eq_ignore_ascii_case("native")) {
        program.parent().ok_or(io::ErrorKind::InvalidData)?
    } else {
        program
    };
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("LARP_MODS_DIR").filter(|n| !n.is_empty()) {
        dirs.push(PathBuf::from(dir));
    }
    for dir in [root, program].map(|d| d.join("mods")) {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    let mut guard = Guard {
        watch_data: mods::title_watch::active() || mods::generic_data_rpf_watch(),
        textures: textures_replaced(
            mods::module_loaded("vise-textures.asi"),
            crate::system::storage::client_connected,
            crate::system::has_loose_textures,
        ),
        ..Guard::default()
    };
    let mut hash = blake3::Hasher::new();
    hash.update(b"Tequila GDeflate mod order v1");
    hash.update(&[guard.watch_data as u8, guard.textures as u8]);
    if !manager::env_off() && !dirs.iter().any(|dir| manager::is_all_off(dir)) {
        module_order(&mut hash, &dirs, mods::module_loaded)?;
        for profile in mods::profiles::active() {
            field(&mut hash, b"profile");
            field(&mut hash, profile.id.as_bytes());
            field(&mut hash, profile.module.as_bytes());
            hash.update(&profile.priority.to_le_bytes());
            hash.update(&(profile.requires.len() as u64).to_le_bytes());
            for required in &profile.requires {
                field(&mut hash, required.as_bytes());
            }
            replacements(&profile.dir.join("files"), &mut guard.loose, |name| {
                mods::profiles::replacement(name).is_some()
            })?;
        }
        guard.archives = archives(&root.join("mods/compat"), mods::overlays::of)?;
    }
    for name in &guard.loose {
        field(&mut hash, b"replacement");
        field(&mut hash, name.as_bytes());
    }
    for (name, ranges) in &guard.archives {
        field(&mut hash, b"archive");
        field(&mut hash, name.as_bytes());
        hash.update(&(ranges.len() as u64).to_le_bytes());
        for range in ranges.iter() {
            hash.update(&range.offset.to_le_bytes());
            hash.update(&range.new);
        }
    }
    guard.order = *hash.finalize().as_bytes();
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patches(file: &str) -> Patches {
        [20, 40]
            .map(|offset| lcp1::Range {
                file: file.into(),
                offset,
                old: [0; 32],
                new: [offset as u8; 32],
                bytes: vec![1; 5].into(),
            })
            .into()
    }

    fn fixture() -> Guard {
        Guard {
            loose: ["cars/blue.ytd", "cars/body.ydr", "packs/custom.rpf"].map(String::from).into(),
            archives: [("world.rpf".into(), patches("world.rpf"))].into(),
            order: [9; 32],
            ..Guard::default()
        }
    }

    fn admitted(guard: &Guard, path: &str, entry: Option<Range<u64>>) -> bool {
        guard.source(path, |_| None).and_then(|s| s.namespace(entry)).is_some()
    }

    #[test]
    fn exact_loose_keys_in_both_drive_spellings_and_redirects_fail_closed() {
        let guard = fixture();
        for name in [
            r"G:\Cars\\.\BLUE.YTD",
            "xG:/cars/BODY.ydr",
            "cars/blue.ytd",
            r"\\?\C:\mods\blue.ytd",
            r"\\server\mods\blue.ytd",
            "hash_ABCD0123456789EF",
            "g:/cars/../blue.ytd",
            "t:/blue.ytd",
            "",
            "g:/",
            "bad\0name",
        ] {
            assert!(!admitted(&guard, name, None), "{name:?}");
        }
        for name in ["car/blue.ytd", "cars/blue.ytd2", "cars/red.ytd", "body.ydr", "cars/body.ydd"] {
            assert!(admitted(&guard, name, None), "{name}");
        }
    }

    #[test]
    fn rpf9_hash_keys_use_the_outer_archive_and_the_entire_stored_extent() {
        let guard = fixture();
        let nested = r"XG:\wOrLD.RPF\sub.rpf\hash_0123456789ABCDEF";
        for name in [nested, "world.rpf", "world.rpf/hash_0000000000000001"] {
            assert!(!admitted(&guard, name, None));
            for hit in [19..21, 20..25, 24..25, 0..90, 39..41, 44..u64::MAX] {
                assert!(!admitted(&guard, name, Some(hit)));
            }
            for stock in [0..20, 25..40, 45..u64::MAX] {
                assert!(admitted(&guard, name, Some(stock)));
            }
        }
        assert!(admitted(&guard, "other.rpf/hash_0123456789abcdef", Some(20..25)));
        assert!(admitted(&guard, "other/world.rpf", None));
        assert!(!admitted(&guard, "PACKS/custom.rpf/hash_0123456789abcdef", Some(1..2)));
        assert!(!admitted(&guard, "clean.rpf", Some(8..8)));
    }

    #[test]
    fn missing_discovery_hint_still_uses_the_accepted_overlay() {
        let guard = fixture();
        let source = guard.source("DATA/other.RPF/hash_0000000000000010", |name| {
            assert_eq!(name, "g:/data/other.rpf");
            Some(patches("data/other.rpf"))
        });
        assert!(source.is_some_and(|s| s.namespace(Some(40..41)).is_none() && s.namespace(Some(25..40)) == Some(guard.order)));
    }

    /// VISE's texture plugin alone, on standby, keeps nobody from the cache. With a client or a file of textures it does.
    #[test]
    fn a_texture_plugin_on_standby_leaves_the_cache_open() {
        for (loaded, client, loose, replaced) in
            [(true, false, false, false), (true, true, false, true), (true, false, true, true), (false, false, false, false)]
        {
            let guard = Guard { textures: textures_replaced(loaded, || client, || loose), order: [3; 32], ..Guard::default() };
            let state = guard.texture_state(client, false);
            assert_eq!(state, if replaced { TextureGuard::Blocked } else { TextureGuard::Clean([3; 32]) });
        }
    }

    #[test]
    fn dynamic_providers_exclude_only_their_file_classes() {
        let mut guard = fixture();
        for name in ["data.rpf", "path/DATA.rpf", "g:/data/ttdb/Pool.TTPF"] {
            assert!(admitted(&guard, name, None));
        }
        guard.textures = true;
        guard.watch_data = true;
        for name in ["data.rpf", "path/DATA.rpf", "g:/data/ttdb/Pool.TTPF"] {
            assert!(!admitted(&guard, name, Some(1..10)));
        }
        for name in ["metadata.rpf", "path/data.rpf2", "data/ttdb/pool.ttpf.meta"] {
            assert!(admitted(&guard, name, None));
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> io::Result<Self> {
            let path = std::env::temp_dir().join(format!("tequila-guard-{}-{test}", std::process::id()));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }

        fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
            let path = self.0.join(name);
            fs::create_dir_all(path.parent().ok_or(io::ErrorKind::InvalidData)?)?;
            fs::write(path, data)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn only_enabled_and_accepted_ranges_enter_the_index() -> io::Result<()> {
        let dir = Folder::new("patches")?;
        let mut ranges = patches("world.rpf").to_vec();
        ranges.extend_from_slice(&patches("packs/a.rpf"));
        dir.write("a/patches/data.PATCH", &lcp1::encode(&ranges))?;
        dir.write("a/patches/bad.patch", b"LCP1")?;
        dir.write("b/patches/off.patch", &lcp1::encode(&patches("off.rpf")))?;
        dir.write("b/disabled.txt", b"")?;
        let index = archives(&dir.0, |name| match name {
            "g:/packs/a.rpf" => Some(patches("packs/a.rpf")),
            "g:/world.rpf" => None, // rejected by Native
            _ => panic!("unexpected candidate {name}"),
        })?;
        assert_eq!(index.len(), 1);
        assert_eq!(index.get("packs/a.rpf"), Some(&patches("packs/a.rpf")));
        Ok(())
    }

    #[test]
    fn loose_index_uses_the_native_resolver() -> io::Result<()> {
        let dir = Folder::new("loose")?;
        dir.write("pack/CAR.YFT", b"")?;
        dir.write("pack/skip.dll", b"")?;
        let mut keys = BTreeSet::new();
        replacements(&dir.0, &mut keys, |path| path == "g:/pack/car.yft")?;
        assert_eq!(keys, BTreeSet::from(["pack/car.yft".into()]));
        Ok(())
    }

    #[test]
    fn active_load_order_invalidates_but_comments_disabled_and_failed_mods_do_not() -> io::Result<()> {
        let dir = Folder::new("order")?;
        for file in ["a.asi", "b.dll", "disabled/off.dll", "failed.asi"] {
            dir.write(file, b"")?;
        }
        let digest = |order: &[u8]| -> io::Result<_> {
            dir.write(manager::ORDER_FILE, order)?;
            let mut h = blake3::Hasher::new();
            module_order(&mut h, std::slice::from_ref(&dir.0), |name| name != "failed.asi")?;
            Ok(h.finalize())
        };
        let ab = digest(b"a.asi\nb.dll")?;
        assert_eq!(ab, digest(b"# comment\noff.dll\nfailed.asi\nA.ASI\nb.dll\na.asi")?);
        assert_ne!(ab, digest(b"b.dll\na.asi")?);
        dir.write("a.asi", b"updated")?;
        assert_ne!(ab, digest(b"a.asi\nb.dll")?);
        Ok(())
    }
}
