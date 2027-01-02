//! `.exe` and `.cmd`/`.bat` mod installers.
//!
//! A self-extracting archive is only located here, so that `install` can unpack it without running it. Any other installer is run
//! only when asked for by name: the folder is noted before and after, and what changed is recorded in `ModLibrary/` as a package
//! that can be switched off and on like every other one.
//! Only changes inside the Tequila folder are seen.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(windows)]
use std::process::Stdio;
use std::time::{SystemTime, UNIX_EPOCH};

use zip::ZipArchive;

use crate::json::{self, Value, obj, strings};
use crate::{bisect, install};

/// How far behind the program's last section an embedded archive may begin.
const SFX_WINDOW: u64 = 1024 * 1024;
/// How many places that look like the start of an archive are examined.
const SFX_CANDIDATES: usize = 16;
/// Files up to this size are hashed for a snapshot; larger ones are compared by size and time.
const HASH_LIMIT: u64 = 64 * 1024 * 1024;
/// Larger files are not copied into `ModLibrary/objects`.
const OBJECT_LIMIT: u64 = 512 * 1024 * 1024;
const MAX_DEPTH: usize = 32;
/// Where the files an installer may remove or replace are copied before it runs.
const BACKUPS: &str = "ModLibrary/installer-backup";
/// Larger files are not copied there.
const BACKUP_LIMIT: u64 = 32 * 1024 * 1024;
/// The folders whose files are copied, besides the runtime files of the root.
const BACKED_UP: [&str; 7] = TRACKED;
/// The folders below the root that a snapshot looks into.
const TRACKED: [&str; 7] = [
    "mods",
    "plugins",
    "scripts",
    "native",
    "mfg",
    "dlss-int8",
    "OptiScaler",
];
const UNTRACKED: [&str; 7] = [
    "ModLibrary",
    "removed",
    "logs",
    "cache",
    "data",
    "saves",
    "bisect-held",
];

/// Whether the entry is a symbolic link or another reparse point.
fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        if meta.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    meta.is_symlink()
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

/// Reads at most `length` bytes from `at`.
fn read_at(file: &mut File, at: u64, length: u64) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(at))?;
    let mut data = Vec::new();
    file.take(length).read_to_end(&mut data)?;
    Ok(data)
}

struct Header {
    arch: &'static str,
    signed_table: bool,
    /// Where the bytes behind the last section begin.
    overlay: u64,
}

/// Reads the PE headers only, so that the size of the program does not matter.
fn header(file: &mut File) -> Option<Header> {
    let dos = read_at(file, 0, 0x40).ok()?;
    if !dos.starts_with(b"MZ") {
        return None;
    }
    let data = read_at(file, u64::from(u32_at(&dos, 0x3c)?), 8 * 1024).ok()?;
    if data.get(..4) != Some(b"PE\0\0".as_slice()) {
        return None;
    }
    let arch = match u16_at(&data, 4)? {
        0x8664 => "x64",
        0x14c => "x86",
        _ => "unknown",
    };
    let count = usize::from(u16_at(&data, 6)?).min(96);
    let optional = 24;
    let optional_size = usize::from(u16_at(&data, 20)?);
    let directories = match u16_at(&data, optional)? {
        0x20b => optional + 112,
        0x10b => optional + 96,
        _ => return None,
    };
    // Entry 4 is the certificate table.
    let signed_table = u32_at(&data, directories - 4)? > 4
        && optional_size >= directories - optional + 40
        && u32_at(&data, directories + 36)? != 0;
    let mut overlay = 0u64;
    for index in 0..count {
        let at = optional + optional_size + index * 40;
        let size = u64::from(u32_at(&data, at + 16)?);
        if size != 0 {
            overlay = overlay.max(u64::from(u32_at(&data, at + 20)?) + size);
        }
    }
    (overlay != 0).then_some(Header {
        arch,
        signed_table,
        overlay,
    })
}

/// The bytes of a file from `base` on, as a file of their own.
struct Tail {
    file: File,
    base: u64,
    length: u64,
    at: u64,
}

impl Read for Tail {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.length.saturating_sub(self.at);
        let take = buffer
            .len()
            .min(usize::try_from(left).unwrap_or(usize::MAX));
        self.file.seek(SeekFrom::Start(self.base + self.at))?;
        let read = self.file.read(&mut buffer[..take])?;
        self.at += read as u64;
        Ok(read)
    }
}

impl Seek for Tail {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.length.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        Ok(self.at)
    }
}

/// Whether `data` begins with a 7z start header that fits into the `left` bytes of the file.
fn seven_z_header(data: &[u8], left: u64) -> bool {
    data.starts_with(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C])
        && data.get(6) == Some(&0)
        && matches!(data.get(7), Some(3 | 4))
        && u64_at(data, 12)
            .zip(u64_at(data, 20))
            .and_then(|(offset, size)| {
                (size != 0).then(|| offset.checked_add(size)?.checked_add(32))?
            })
            .is_some_and(|end| end <= left)
}

fn zip_at(path: &Path, base: u64, length: u64) -> bool {
    File::open(path).is_ok_and(|file| {
        let tail = Tail {
            file,
            base,
            length,
            at: 0,
        };
        ZipArchive::new(tail).is_ok_and(|archive| !archive.is_empty())
    })
}

/// The `7z` or `zip` archive a self-extracting program carries behind its last section, and where it begins.
pub(crate) fn find_sfx(path: &Path) -> Option<(&'static str, u64)> {
    let mut file = File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    let overlay = header(&mut file)?.overlay;
    let window = read_at(&mut file, overlay, SFX_WINDOW + 32).ok()?;
    let mut zips = 0;
    for at in 0..window.len() {
        let offset = overlay + at as u64;
        let data = &window[at..];
        if seven_z_header(data, length - offset) {
            return Some(("7z", offset));
        }
        if data.starts_with(b"PK\x03\x04") && zips < SFX_CANDIDATES {
            zips += 1;
            if zip_at(path, offset, length - offset) {
                return Some(("zip", offset));
            }
        }
    }
    None
}

/// SHA-256 fed piece by piece, so that large files are never held in memory.
struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    used: usize,
    length: u64,
}

impl Sha256 {
    fn new() -> Sha256 {
        Sha256 {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            block: [0; 64],
            used: 0,
            length: 0,
        }
    }

    fn compress(&mut self) {
        const K: [u32; 64] = [
            0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
            0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
            0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
            0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
            0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
            0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
            0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
            0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
            0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
            0xc67178f2,
        ];
        let mut w = [0u32; 64];
        for (word, bytes) in w.iter_mut().zip(self.block.chunks_exact(4)) {
            *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (k, w) in K.iter().zip(w) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ (!e & g);
            let first = h
                .wrapping_add(s1)
                .wrapping_add(choose)
                .wrapping_add(*k)
                .wrapping_add(w);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            (h, g, f, e) = (g, f, e, d.wrapping_add(first));
            (d, c, b, a) = (c, b, a, first.wrapping_add(s0.wrapping_add(majority)));
        }
        for (state, add) in self.state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *state = state.wrapping_add(add);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.length += data.len() as u64;
        while !data.is_empty() {
            let take = data.len().min(64 - self.used);
            self.block[self.used..self.used + take].copy_from_slice(&data[..take]);
            self.used += take;
            data = &data[take..];
            if self.used == 64 {
                self.compress();
                self.used = 0;
            }
        }
    }

    fn hex(mut self) -> String {
        let bits = self.length * 8;
        self.update(&[0x80]);
        while self.used != 56 {
            self.update(&[0]);
        }
        self.update(&bits.to_be_bytes());
        self.state
            .iter()
            .map(|word| format!("{word:08x}"))
            .collect()
    }
}

/// Copies `from` to `to` and returns the SHA-256 of what was copied.
fn hash_copy(from: &mut impl Read, to: &mut impl Write) -> io::Result<String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(hash.hex()),
            Ok(read) => {
                hash.update(&buffer[..read]);
                to.write_all(&buffer[..read])?;
            }
            Err(why) if why.kind() == io::ErrorKind::Interrupted => {}
            Err(why) => return Err(why),
        }
    }
}

fn hash_file(path: &Path) -> io::Result<String> {
    hash_copy(&mut File::open(path)?, &mut io::sink())
}

#[derive(Debug)]
pub struct ExeInfo {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// `exe` or `script`.
    pub kind: &'static str,
    pub arch: &'static str,
    pub signed_table: bool,
    pub sfx_kind: Option<&'static str>,
    pub sfx_offset: Option<u64>,
}

impl ExeInfo {
    pub fn to_json(&self) -> Value {
        obj([
            ("path", json::str(self.path.to_string_lossy())),
            ("name", json::str(&self.name)),
            ("size", Value::Int(self.size as i64)),
            ("sha256", json::str(&self.sha256)),
            ("kind", json::str(self.kind)),
            ("arch", json::str(self.arch)),
            ("signed", Value::Bool(self.signed_table)),
            ("sfx", Value::Bool(self.sfx_kind.is_some())),
            ("sfx_kind", json::str(self.sfx_kind.unwrap_or(""))),
        ])
    }
}

fn is_script(name: &str) -> bool {
    matches!(crate::scan::extension(name).as_str(), "cmd" | "bat")
}

/// Checks that `path` is an ordinary `.exe`, `.cmd` or `.bat` file and returns its name and size.
fn program(path: &Path) -> Result<(String, u64), String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|why| format!("cannot read {}: {why}", path.display()))?;
    if is_link(&meta) {
        return Err("links are not followed".into());
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or("choose an .exe, .cmd or .bat file")?;
    if !meta.is_file() || !(is_script(&name) || crate::scan::extension(&name) == "exe") {
        return Err(format!("{name} is not an .exe, .cmd or .bat file"));
    }
    Ok((name, meta.len()))
}

/// What can be told about an installer without running it.
pub fn inspect(path: &Path) -> Result<ExeInfo, String> {
    let (name, size) = program(path)?;
    let cannot = |why: io::Error| format!("cannot read {name}: {why}");
    let mut file = File::open(path).map_err(cannot)?;
    let script = is_script(&name);
    let header = if script { None } else { header(&mut file) };
    let sha256 = hash_file(path).map_err(cannot)?;
    let sfx = if script { None } else { find_sfx(path) };
    Ok(ExeInfo {
        path: path.to_owned(),
        size,
        sha256,
        kind: if script { "script" } else { "exe" },
        arch: if script {
            "script"
        } else {
            header.as_ref().map_or("unknown", |h| h.arch)
        },
        signed_table: header.is_some_and(|h| h.signed_table),
        sfx_kind: sfx.map(|(kind, _)| kind),
        sfx_offset: sfx.map(|(_, offset)| offset),
        name,
    })
}

#[derive(Debug)]
pub struct Entry {
    /// The path as it is spelled on disk, with forward slashes.
    rel: String,
    size: u64,
    mtime_ns: u128,
    sha256: Option<String>,
}

/// The files of a folder, by lower-case relative path.
#[derive(Debug, Default)]
pub struct Snapshot(BTreeMap<String, Entry>);

/// Walks one folder. Below the root only the tracked folders are entered, and links never are.
fn walk(
    folder: &Path,
    prefix: &str,
    depth: usize,
    before: Option<&Snapshot>,
    out: &mut Snapshot,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!("folders nested too deeply in {}", folder.display()));
    }
    let cannot = |why: io::Error| format!("cannot list {}: {why}", folder.display());
    for entry in fs::read_dir(folder).map_err(cannot)? {
        let entry = entry.map_err(cannot)?;
        let meta = entry.metadata().map_err(cannot)?;
        if is_link(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = format!("{prefix}{name}");
        let listed = |list: &[&str]| list.iter().any(|l| l.eq_ignore_ascii_case(&name));
        if meta.is_dir() {
            if !listed(&UNTRACKED) && (depth > 0 || listed(&TRACKED)) {
                walk(&entry.path(), &format!("{rel}/"), depth + 1, before, out)?;
            }
            continue;
        }
        let key = rel.to_lowercase();
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        // Afterwards only what had a hash before, or is new, needs one.
        let wanted = meta.len() <= HASH_LIMIT
            && before.is_none_or(|b| b.0.get(&key).is_none_or(|e| e.sha256.is_some()));
        // A file that cannot be read is still compared by size and time.
        let sha256 = wanted.then(|| hash_file(&entry.path()).ok()).flatten();
        out.0.insert(
            key,
            Entry {
                rel,
                size: meta.len(),
                mtime_ns,
                sha256,
            },
        );
    }
    Ok(())
}

/// Notes every file of the root and of its tracked folders.
pub fn snapshot(root: &Path) -> Result<Snapshot, String> {
    let mut out = Snapshot::default();
    walk(root, "", 0, None, &mut out)?;
    Ok(out)
}

#[derive(Debug, Default)]
pub struct DiffResult {
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub deleted: Vec<String>,
    /// What happened to protected files, which no package takes: `(added|changed|deleted, path)`.
    pub protected: Vec<(&'static str, String)>,
}

fn protected(rel: &str) -> bool {
    let parts: Vec<String> = rel.split('/').map(str::to_owned).collect();
    install::is_protected(&parts)
}

/// What changed since `before`. Files that no mod may touch are listed apart.
pub fn diff(root: &Path, before: &Snapshot) -> Result<DiffResult, String> {
    let mut after = Snapshot::default();
    walk(root, "", 0, Some(before), &mut after)?;
    let mut out = DiffResult::default();
    for (key, new) in &after.0 {
        let guarded = protected(&new.rel);
        match before.0.get(key) {
            None if guarded => out.protected.push(("added", new.rel.clone())),
            None => out.added.push(new.rel.clone()),
            Some(old) => {
                let same = old.size == new.size
                    && match (&old.sha256, &new.sha256) {
                        (Some(a), Some(b)) => a == b,
                        _ => old.mtime_ns == new.mtime_ns,
                    };
                if !same && guarded {
                    out.protected.push(("changed", new.rel.clone()));
                } else if !same {
                    out.modified.push(new.rel.clone());
                }
            }
        }
    }
    for (key, old) in &before.0 {
        if after.0.contains_key(key) {
            continue;
        }
        if protected(&old.rel) {
            out.protected.push(("deleted", old.rel.clone()));
        } else {
            out.deleted.push(old.rel.clone());
        }
    }
    Ok(out)
}

/// Copies a file of the root into `ModLibrary/objects` under its SHA-256, which is returned.
fn store(root: &Path, rel: &str) -> Result<String, String> {
    let cannot = |why: io::Error| why.to_string();
    let source = root.join(rel);
    if fs::metadata(&source).map_err(cannot)?.len() > OBJECT_LIMIT {
        return Err(format!("larger than {OBJECT_LIMIT} bytes"));
    }
    let objects = "ModLibrary/objects";
    // Refuses a link on the way there.
    install::destination(root, &format!("{objects}/new"))?;
    fs::create_dir_all(root.join(objects)).map_err(cannot)?;
    let temporary = root.join(format!("{objects}/.tq-object-{}.tmp", std::process::id()));
    let stored = (|| -> Result<String, String> {
        let mut file = File::create(&temporary).map_err(cannot)?;
        let mut from = File::open(&source).map_err(cannot)?;
        let hash = hash_copy(&mut from, &mut file).map_err(cannot)?;
        file.sync_all().map_err(cannot)?;
        drop(file);
        let object = format!("{objects}/{}/{hash}", &hash[..2]);
        let there = install::destination(root, &object)?;
        let object = root.join(object);
        if !there || hash_file(&object).map_err(cannot)? != hash {
            fs::create_dir_all(object.parent().ok_or("no parent folder")?).map_err(cannot)?;
            fs::rename(&temporary, &object).map_err(cannot)?;
        }
        Ok(hash)
    })();
    // Gone already if it was renamed into place.
    let _ = fs::remove_file(&temporary);
    stored
}

/// The library as it is, or an empty one. One that cannot be understood is never written over.
fn library(root: &Path) -> Result<Value, String> {
    let mut state = if install::destination(root, "ModLibrary/state.json")? {
        crate::gui::read_library_state(root)?
    } else {
        obj([("packages", Value::Obj(Vec::new()))])
    };
    let Value::Obj(top) = &mut state else {
        return Err("ModLibrary/state.json is invalid".into());
    };
    if !top.iter().any(|(k, _)| k == "packages") {
        top.push(("packages".into(), Value::Obj(Vec::new())));
    }
    if !matches!(state.get("packages"), Some(Value::Obj(_))) {
        return Err("ModLibrary/state.json is invalid".into());
    }
    Ok(state)
}

fn slug(stem: &str) -> String {
    let words: Vec<String> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    if words.is_empty() {
        "installer".into()
    } else {
        words.join("-")
    }
}

fn title_of(stem: &str) -> String {
    let words: Vec<&str> = stem
        .split(['_', '-', '.', ' '])
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        stem.to_owned()
    } else {
        words.join(" ")
    }
}

/// Adds the package of the installer `exe_name`, or brings the one from an earlier run of it up to date. Returns its id.
fn register(
    root: &Path,
    exe_name: &str,
    title: &str,
    files: Vec<(String, String)>,
    deleted: &[String],
) -> Result<String, String> {
    let mut state = library(root)?;
    let Value::Obj(top) = &mut state else {
        return Err("ModLibrary/state.json is invalid".into());
    };
    let Some((_, Value::Obj(packages))) = top.iter_mut().find(|(k, _)| k == "packages") else {
        return Err("ModLibrary/state.json is invalid".into());
    };
    let base = slug(exe_name.rsplit_once('.').map_or(exe_name, |(stem, _)| stem));
    let mut id = base.clone();
    let mut number = 1;
    // An id that another package has is not taken over.
    let at = loop {
        let at = packages.iter().position(|(k, _)| *k == id);
        let ours = at.is_none_or(|at| {
            packages[at].1.get("version").and_then(Value::as_str) == Some(exe_name)
        });
        if ours {
            break at;
        }
        number += 1;
        id = format!("{base}-{number}");
    };
    let key = |rel: &str| rel.replace('\\', "/").to_lowercase();
    let incoming: std::collections::BTreeSet<String> =
        files.iter().map(|(rel, _)| key(rel)).collect();
    // A file belongs to one package: the one that wrote it last.
    for (index, (_, package)) in packages.iter_mut().enumerate() {
        if Some(index) == at {
            continue;
        }
        let Value::Obj(members) = package else {
            continue;
        };
        if let Some((_, Value::Obj(owned))) = members.iter_mut().find(|(k, _)| k == "files") {
            owned.retain(|(rel, _)| !incoming.contains(&key(rel)));
        }
    }
    let mut merged = match at.and_then(|at| packages[at].1.get("files")) {
        Some(Value::Obj(files)) => files.clone(),
        _ => Vec::new(),
    };
    merged.retain(|(rel, _)| {
        !incoming.contains(&key(rel)) && !deleted.iter().any(|gone| key(gone) == key(rel))
    });
    merged.retain(|(rel, _)| launcher_trackable(rel));
    merged.extend(files.into_iter().map(|(rel, hash)| (rel, json::str(hash))));
    let package = obj([
        ("id", json::str(&id)),
        ("title", json::str(title)),
        ("version", json::str(exe_name)),
        ("enabled", Value::Bool(true)),
        ("manual", Value::Bool(false)),
        ("files", Value::Obj(merged)),
    ]);
    match at {
        Some(at) => packages[at].1 = package,
        None => packages.push((id.clone(), package)),
    }
    crate::gui::write_library_state(root, &state)?;
    Ok(id)
}

#[derive(Debug, Default)]
pub struct TrackResult {
    pub exit_code: Option<i32>,
    /// Empty when no package was recorded.
    pub package_id: String,
    pub title: String,
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub deleted: Vec<String>,
    pub warnings: Vec<String>,
}

impl TrackResult {
    pub fn to_json(&self) -> Value {
        obj([
            (
                "exit_code",
                self.exit_code
                    .map_or(Value::Null, |code| Value::Int(code.into())),
            ),
            ("package_id", json::str(&self.package_id)),
            ("title", json::str(&self.title)),
            ("added", strings(&self.added)),
            ("modified", strings(&self.modified)),
            ("deleted", strings(&self.deleted)),
            ("warnings", strings(&self.warnings)),
        ])
    }
}

/// Whether Tequila Launcher's `ModLibrary` accepts `rel` inside a package's `files` map.
/// Files left out stay on disk untouched, and get a warning so the user knows.
fn launcher_trackable(rel: &str) -> bool {
    let lower = rel.replace('\\', "/").to_ascii_lowercase();
    let s = lower.strip_prefix("native/").unwrap_or(&lower);
    let ok_root = matches!(
        s,
        "vicehook.dll" | "vise_core.dll" | "vicehook.ini" | "vise.ini" | "xinput1_4.dll"
    ) || ["mods/", "plugins/", "scripts/", "profiles/", "packages/"]
        .iter()
        .any(|prefix| s.starts_with(prefix));
    if !ok_root {
        return false;
    }
    let parts: Vec<&str> = s.split('/').collect();
    if parts.iter().any(|part| {
        part.starts_with('.')
            || matches!(
                *part,
                "disabled"
                    | "removed"
                    | "compat-auto-off"
                    | "all-off.txt"
                    | "order.txt"
                    | "disabled.txt"
            )
    }) {
        return false;
    }
    let file = *parts.last().unwrap_or(&"");
    if s.starts_with("profiles/") && !file.ends_with(".json") {
        return false;
    }
    let ext = crate::scan::extension(file);
    let program = matches!(
        ext.as_str(),
        "exe" | "bat" | "cmd" | "com" | "scr" | "msi" | "ps1" | "vbs" | "js" | "reg" | "lnk"
    );
    if program {
        return false;
    }
    // Graphics runtime libraries belong to the engine or the game, not to a package.
    let runtime = file.ends_with(".dll")
        && (file.starts_with("sl.")
            || file.starts_with("amd_ags")
            || matches!(file, "d3d12core.dll" | "d3d12sdklayers.dll"));
    !runtime
        && !matches!(
            file,
            "tequila.exe" | "tequila_native.dll" | "tequila-native.exe" | "render.pack"
        )
}

/// Whether a folder or file of this name is switched off, or a spare copy.
fn set_aside(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "disabled" || name.ends_with(".disabled") || name.ends_with(".bak")
}

/// Lists the files of `folder` under their lower-case relative path. Links and switched-off files are left out.
fn list(
    root: &Path,
    folder: &str,
    depth: usize,
    out: &mut BTreeMap<String, (String, fs::Metadata)>,
) -> Result<(), String> {
    let path = root.join(folder);
    let cannot = |why: io::Error| format!("cannot list {}: {why}", path.display());
    if depth > MAX_DEPTH {
        return Err(format!("folders nested too deeply in {}", path.display()));
    }
    for entry in fs::read_dir(&path).map_err(cannot)? {
        let entry = entry.map_err(cannot)?;
        let meta = entry.metadata().map_err(cannot)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_link(&meta) || set_aside(&name) {
            continue;
        }
        let rel = if folder.is_empty() {
            name.clone()
        } else {
            format!("{folder}/{name}")
        };
        if meta.is_dir() {
            let skipped = ["logs", "cache", "saves", "removed"]
                .iter()
                .any(|s| name.eq_ignore_ascii_case(s));
            // The root is listed for its own files only.
            if !folder.is_empty() && !skipped {
                list(root, &rel, depth + 1, out)?;
            }
        } else if !folder.is_empty()
            || matches!(
                crate::scan::extension(&name).as_str(),
                "dll" | "asi" | "ini" | "lua" | "luau"
            )
        {
            out.insert(rel.to_lowercase(), (rel, meta));
        }
    }
    Ok(())
}

fn listing(root: &Path) -> Result<BTreeMap<String, (String, fs::Metadata)>, String> {
    let mut out = BTreeMap::new();
    list(root, "", 0, &mut out)?;
    for folder in BACKED_UP {
        let mut path = root.to_owned();
        let real = folder.split('/').all(|part| {
            path.push(part);
            fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir() && !is_link(&meta))
        });
        if real {
            list(root, folder, 1, &mut out)?;
        }
    }
    Ok(out)
}

fn same_content(a: &Path, b: &Path) -> bool {
    matches!((fs::read(a), fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

#[derive(Debug)]
struct Kept {
    rel: String,
    size: u64,
    mtime: Option<SystemTime>,
    copied: bool,
}

/// The files as they were before the installer ran.
#[derive(Debug)]
struct Backup {
    /// Relative to the root, without a trailing slash.
    folder: String,
    files: BTreeMap<String, Kept>,
}

impl Backup {
    fn take(root: &Path) -> Result<Backup, String> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let mut folder = format!("{BACKUPS}/{stamp}");
        let mut number = 1;
        while root.join(&folder).exists() {
            number += 1;
            folder = format!("{BACKUPS}/{stamp}-{number}");
        }
        let mut backup = Backup {
            folder,
            files: BTreeMap::new(),
        };
        for (key, (rel, meta)) in listing(root)? {
            let copied = meta.len() <= BACKUP_LIMIT;
            if copied && let Err(why) = backup.copy(root, &rel) {
                // Nothing has run yet, so the partial copy is not needed.
                let _ = fs::remove_dir_all(root.join(&backup.folder));
                return Err(format!("cannot back up `{rel}`: {why}"));
            }
            backup.files.insert(
                key,
                Kept {
                    rel,
                    size: meta.len(),
                    mtime: meta.modified().ok(),
                    copied,
                },
            );
        }
        Ok(backup)
    }

    fn copy(&self, root: &Path, rel: &str) -> Result<(), String> {
        let to = format!("{}/{rel}", self.folder);
        // Refuses a link on the way there.
        install::destination(root, &to)?;
        let to = root.join(to);
        let cannot = |why: io::Error| why.to_string();
        fs::create_dir_all(to.parent().ok_or("no parent folder")?).map_err(cannot)?;
        fs::copy(root.join(rel), to).map_err(cannot)?;
        Ok(())
    }

    /// Whether the file `rel` is new or differs from what it was.
    fn changed(&self, root: &Path, rel: &str) -> bool {
        let Some(old) = self.files.get(&rel.to_lowercase()) else {
            return true;
        };
        let now = root.join(rel);
        let Ok(meta) = fs::metadata(&now) else {
            return true;
        };
        if meta.len() != old.size {
            true
        } else if old.copied {
            !same_content(&root.join(&self.folder).join(&old.rel), &now)
        } else {
            meta.modified().ok() != old.mtime
        }
    }

    /// Copies what the installer put into `plugins/` and `scripts/` to the same place below `native/`.
    fn mirror(&self, root: &Path, warnings: &mut Vec<String>) -> usize {
        if !root.join("native").is_dir() {
            return 0;
        }
        let files = match listing(root) {
            Ok(files) => files,
            Err(why) => {
                warnings.push(format!("nothing was mirrored into native/: {why}"));
                return 0;
            }
        };
        let mut count = 0;
        for (key, (rel, _)) in &files {
            let extension = crate::scan::extension(rel);
            let wanted = if key.starts_with("plugins/") {
                matches!(extension.as_str(), "dll" | "asi")
            } else {
                key.starts_with("scripts/")
                    && !matches!(
                        extension.as_str(),
                        "dll"
                            | "asi"
                            | "exe"
                            | "bat"
                            | "cmd"
                            | "com"
                            | "scr"
                            | "msi"
                            | "ps1"
                            | "vbs"
                            | "js"
                            | "reg"
                            | "lnk"
                            | "log"
                            | "tmp"
                    )
            };
            if !wanted || protected(rel) || !self.changed(root, rel) {
                continue;
            }
            let twin = format!("native/{rel}");
            match self.mirror_file(root, rel, &twin) {
                Ok(true) => count += 1,
                Ok(false) => {}
                Err(why) => warnings.push(format!("`{rel}` was not mirrored to `{twin}`: {why}")),
            }
        }
        count
    }

    fn mirror_file(&self, root: &Path, rel: &str, twin: &str) -> Result<bool, String> {
        let (folder, name) = twin.rsplit_once('/').ok_or("no parent folder")?;
        if ["disabled", ".disabled"]
            .iter()
            .any(|off| root.join(format!("{folder}/{off}/{name}")).exists())
            || root.join(format!("{twin}.disabled")).exists()
        {
            return Err("it is switched off there".into());
        }
        if install::destination(root, twin)? {
            // The installer's own native file wins over a copy of the other one.
            if self.changed(root, twin) || same_content(&root.join(rel), &root.join(twin)) {
                return Ok(false);
            }
            let kept = self.files.get(&twin.to_lowercase());
            if !kept.is_some_and(|kept| kept.copied) {
                self.copy(root, twin)?;
            }
        }
        let cannot = |why: io::Error| why.to_string();
        fs::create_dir_all(root.join(folder)).map_err(cannot)?;
        // Replaced in one step. The name is one that `install` sweeps up if this run is killed.
        let temporary = root.join(format!("{folder}/.tq-install-{}.tmp", std::process::id()));
        let copied = fs::copy(root.join(rel), &temporary)
            .and_then(|_| fs::rename(&temporary, root.join(twin)));
        if copied.is_err() {
            // Ours alone; the error to report is the first one.
            let _ = fs::remove_file(&temporary);
        }
        copied.map_err(cannot)?;
        Ok(true)
    }

    /// Names the code files the installer removed, and drops the copies of files that did not change. With `prune` false
    /// every copy stays.
    fn finish(&self, root: &Path, prune: bool, warnings: &mut Vec<String>) {
        let mut saved = Vec::new();
        let mut lost = Vec::new();
        let mut replaced = Vec::new();
        for old in self.files.values() {
            let code = matches!(
                crate::scan::extension(&old.rel).as_str(),
                "dll" | "asi" | "lua" | "luau"
            );
            let there = root.join(&old.rel).exists();
            if !old.copied && there && self.changed(root, &old.rel) {
                replaced.push(format!("`{}`", old.rel));
            }
            if (code || !old.copied) && !there {
                let list = if old.copied { &mut saved } else { &mut lost };
                list.push(format!("`{}`", old.rel));
            }
            if prune && old.copied && !self.changed(root, &old.rel) {
                // A copy that cannot be removed only takes space.
                let _ = fs::remove_file(root.join(&self.folder).join(&old.rel));
            }
        }
        remove_empty(&root.join(&self.folder));
        let _ = fs::remove_dir(root.join(BACKUPS));
        if !saved.is_empty() {
            warnings.push(format!(
                "WARNING: the installer deleted {}; recover from `{}/`",
                saved.join(", "),
                self.folder
            ));
        }
        if !replaced.is_empty() {
            warnings.push(format!(
                "WARNING: the installer changed {}, too large to have been backed up",
                replaced.join(", ")
            ));
        }
        if !lost.is_empty() {
            warnings.push(format!(
                "WARNING: the installer deleted {}, too large to have been backed up",
                lost.join(", ")
            ));
        }
        if root.join(&self.folder).is_dir() {
            warnings.push(format!(
                "previous versions of replaced or removed files are kept in `{}/`",
                self.folder
            ));
        }
    }
}

/// Removes `folder` and the folders below it that hold no file.
fn remove_empty(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            remove_empty(&entry.path());
        }
    }
    // Fails while something is inside, which is what is wanted.
    let _ = fs::remove_dir(folder);
}

/// Records what changed since `before` as the package of `exe_name`.
fn track(
    root: &Path,
    exe_name: &str,
    before: &Snapshot,
    exit_code: Option<i32>,
) -> Result<TrackResult, String> {
    let changes = diff(root, before)?;
    let stem = exe_name.rsplit_once('.').map_or(exe_name, |(stem, _)| stem);
    let mut result = TrackResult {
        exit_code,
        title: title_of(stem),
        ..Default::default()
    };
    if exit_code != Some(0) {
        result
            .warnings
            .push("the installer did not report success; check what it changed".into());
    }
    for (what, rel) in &changes.protected {
        result.warnings.push(format!(
            "WARNING: the installer {what} the protected file `{rel}`; it is not backed up or part of the package, so verify the game files"
        ));
    }
    let mut files = Vec::new();
    for rel in changes.added.iter().chain(&changes.modified) {
        if !launcher_trackable(rel) {
            result.warnings.push(format!(
                "`{rel}` was left on disk (not recorded in ModLibrary so the launcher stays compatible)"
            ));
            continue;
        }
        match store(root, rel) {
            Ok(hash) => files.push((rel.clone(), hash)),
            Err(why) => result
                .warnings
                .push(format!("`{rel}` is not part of the package: {why}")),
        }
    }
    for rel in &changes.modified {
        result.warnings.push(format!(
            "WARNING: `{rel}` existed before and was changed, it is not solely this package's; turning the package off removes the file, so keep a copy first"
        ));
    }
    if !files.is_empty() {
        // The installer has run by now, so a failure here must not hide what it changed.
        match register(root, exe_name, &result.title, files, &changes.deleted) {
            Ok(id) => result.package_id = id,
            Err(why) => result
                .warnings
                .push(format!("the package could not be recorded: {why}")),
        }
    }
    result.added = changes.added;
    result.modified = changes.modified;
    result.deleted = changes.deleted;
    Ok(result)
}

/// Whether the file lies in a folder that belongs to Windows or to installed programs.
fn system_file(path: &Path) -> bool {
    ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .filter_map(|folder| fs::canonicalize(folder).ok())
        .any(|folder| path.starts_with(folder))
}

/// The command that runs a batch script through the command interpreter of Windows, named by its full path.
#[cfg(windows)]
fn script_command(name: &str, script: &Path) -> Result<Command, String> {
    use std::os::windows::process::CommandExt as _;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleCP() -> u32;
    }
    let path = script.to_string_lossy();
    // The interpreter expands `%` even between quotes, and cannot start in a network folder.
    if path.contains('%') {
        return Err(format!(
            "{name}: move the script to a folder without `%` in its path"
        ));
    }
    if path.starts_with(r"\\") {
        return Err(format!("{name}: copy the script to a local drive first"));
    }
    let windows = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .ok_or("cannot find the Windows folder")?;
    let mut command = Command::new(windows.join(r"System32\cmd.exe"));
    // SAFETY: takes nothing and touches no memory of ours.
    let console = unsafe { GetConsoleCP() } != 0;
    let redirect = if console {
        // Standard output is kept for the result of this tool.
        command.stdout(io::stderr());
        ""
    } else {
        // The script gets a window of its own, and has to be told to read from and write to it.
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        " <CONIN$ >CONOUT$ 2>&1"
    };
    // Quoted by hand: the usual quoting leaves `&` and `^` in a path without spaces open to the interpreter. `/s` removes
    // only the outer quotes.
    command.args(["/d", "/v:off", "/s", "/c"]);
    command.raw_arg(format!("\"\"{path}\"{redirect}\""));
    Ok(command)
}

#[cfg(not(windows))]
fn script_command(name: &str, _script: &Path) -> Result<Command, String> {
    Err(format!("{name}: scripts can only be run on Windows"))
}

/// Runs the installer in its own folder, waits for it, and records what it changed in the Tequila folder.
pub fn run_and_track(root: &Path, exe: &Path) -> Result<TrackResult, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    let _lock = bisect::lock(root)?;
    install::bisect_guard(root)?;
    if install::game_running(root) {
        return Err("close the game before changing mods".into());
    }
    let (name, _) = program(exe)?;
    let full = fs::canonicalize(exe).map_err(|why| format!("cannot read {name}: {why}"))?;
    if system_file(&full) || protected(&name) {
        return Err(format!(
            "{name} is a system or game file, not a mod installer"
        ));
    }
    // A library that cannot be written to is found out before anything runs.
    library(root)?;
    let before = snapshot(root)?;
    // The full path; only a script has an interpreter in between.
    let exe = std::path::absolute(exe).map_err(|why| format!("cannot find {name}: {why}"))?;
    let mut command = if is_script(&name) {
        script_command(&name, &exe)?
    } else {
        Command::new(&exe)
    };
    // Installers look for their data files beside themselves.
    let folder = exe.parent().unwrap_or(root);
    let backup = Backup::take(root)?;
    let started = SystemTime::now();
    let status = command.current_dir(folder).status().map_err(|why| {
        // Nothing ran, so nothing needs the copies.
        let _ = fs::remove_dir_all(root.join(&backup.folder));
        let _ = fs::remove_dir(root.join(BACKUPS));
        // `ERROR_ELEVATION_REQUIRED`.
        if why.raw_os_error() == Some(740) {
            format!("{name} asks for administrator rights, which the mod tool does not give")
        } else {
            format!("cannot start {name}: {why}")
        }
    })?;
    let early = started.elapsed().is_ok_and(|time| time.as_secs() < 2);
    let mut warnings = Vec::new();
    // Before the changes are recorded, so that the mirrored files belong to the package.
    let mirrored = backup.mirror(root, &mut warnings);
    if mirrored != 0 {
        warnings.push(format!("mirrored {mirrored} file(s) into native/"));
    }
    // An installer that may still be running can remove more, so every copy stays.
    backup.finish(root, !early, &mut warnings);
    let mut result = track(root, &name, &before, status.code())
        .map_err(|why| format!("{why}\n{}", warnings.join("\n")))?;
    result.warnings.append(&mut warnings);
    if early {
        result.warnings.push(
            "the installer closed almost at once; if it is still open, what it changes now is not tracked".into(),
        );
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pe::sample;
    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    struct Temp(PathBuf);

    impl Temp {
        fn new(name: &str) -> Temp {
            let path =
                std::env::temp_dir().join(format!("tq-modtool-exe-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(path.join("root")).unwrap();
            Temp(path)
        }

        fn root(&self) -> PathBuf {
            self.0.join("root")
        }

        fn write(&self, path: &str, data: &[u8]) -> PathBuf {
            let path = self.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, data).unwrap();
            path
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn stub() -> Vec<u8> {
        sample::build(&sample::Spec::default())
    }

    #[test]
    fn streamed_sha256_matches() {
        for length in [0, 3, 55, 56, 64, 65, 200_000] {
            let data = vec![0x61; length];
            let mut hash = Sha256::new();
            for piece in data.chunks(7) {
                hash.update(piece);
            }
            assert_eq!(hash.hex(), crate::scan::sha256(&data), "{length}");
        }
    }

    #[test]
    fn finds_embedded_zip_sfx() {
        let temp = Temp::new("zip");
        let mut zip = ZipWriter::new(io::Cursor::new(Vec::new()));
        zip.start_file("scripts/a.lua", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"a").unwrap();
        let mut data = stub();
        let offset = data.len() as u64;
        data.extend(zip.finish().unwrap().into_inner());
        let exe = temp.write("pack.exe", &data);
        assert_eq!(find_sfx(&exe), Some(("zip", offset)));
        let info = inspect(&exe).unwrap();
        assert_eq!((info.arch, info.sfx_kind), ("x64", Some("zip")));
        assert!(!info.signed_table);
        let report = install::install(&temp.root(), &[exe], true);
        assert!(report.applied, "{report:?}");
        assert_eq!(fs::read(temp.root().join("scripts/a.lua")).unwrap(), b"a");
        assert!(
            report.warnings.iter().any(
                |w| w.contains("self-extracting zip archive (unpacked safely without running)")
            )
        );
    }

    #[test]
    fn finds_embedded_7z_sfx() {
        let temp = Temp::new("seven");
        let mut data = stub();
        let offset = data.len() as u64;
        data.extend([b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, 0, 4, 0, 0, 0, 0]);
        data.extend(8u64.to_le_bytes());
        data.extend(8u64.to_le_bytes());
        data.extend([0; 4 + 16]);
        let exe = temp.write("pack.exe", &data);
        assert_eq!(find_sfx(&exe), Some(("7z", offset)));
        // A header that points past the end of the file is not one.
        data.truncate(data.len() - 1);
        assert_eq!(find_sfx(&temp.write("short.exe", &data)), None);
    }

    #[test]
    fn regular_exe_not_mistaken_for_sfx() {
        let temp = Temp::new("regular");
        let mut data = stub();
        assert_eq!(find_sfx(&temp.write("plain.exe", &data)), None);
        data.extend(b"PK\x03\x04 and 7z\xbc\xaf\x27\x1c, but no archive");
        let exe = temp.write("noise.exe", &data);
        assert_eq!(find_sfx(&exe), None);
        let report = install::install(&temp.root(), &[exe], true);
        assert!(report.ok() && !report.applied, "{report:?}");
        assert_eq!(report.items[0].action.name(), "run-exe");
    }

    #[test]
    fn snapshot_diff_and_track_registers_package() {
        let temp = Temp::new("track");
        temp.write("root/mods/old.ini", b"one");
        temp.write("root/mods/gone.ini", b"gone");
        let before = snapshot(&temp.root()).unwrap();
        temp.write("root/mods/old.ini", b"two");
        temp.write("root/plugins/New.asi", b"new");
        temp.write("root/logs/run.log", b"log");
        temp.write("root/elsewhere/x.bin", b"x");
        fs::remove_file(temp.root().join("mods/gone.ini")).unwrap();

        let result = track(&temp.root(), "My_Mod-Setup.exe", &before, Some(0)).unwrap();
        assert_eq!(result.added, ["plugins/New.asi"]);
        assert_eq!(result.modified, ["mods/old.ini"]);
        assert_eq!(result.deleted, ["mods/gone.ini"]);
        assert_eq!(result.package_id, "my-mod-setup");
        assert_eq!(result.title, "My Mod Setup");

        let state = crate::gui::read_library_state(&temp.root()).unwrap();
        let package = state.get("packages").unwrap().get("my-mod-setup").unwrap();
        assert_eq!(package.get("enabled"), Some(&Value::Bool(true)));
        for (rel, data) in [("plugins/New.asi", "new"), ("mods/old.ini", "two")] {
            let hash = package.get("files").unwrap().get(rel).unwrap();
            let hash = hash.as_str().unwrap();
            let object = temp
                .root()
                .join(format!("ModLibrary/objects/{}/{hash}", &hash[..2]));
            assert_eq!(fs::read(object).unwrap(), data.as_bytes());
        }

        // A second run of the same installer keeps what it put there before.
        let before = snapshot(&temp.root()).unwrap();
        temp.write("root/scripts/more.lua", b"more");
        let again = track(&temp.root(), "My_Mod-Setup.exe", &before, Some(0)).unwrap();
        assert_eq!(again.package_id, "my-mod-setup");
        let state = crate::gui::read_library_state(&temp.root()).unwrap();
        let package = state.get("packages").unwrap().get("my-mod-setup").unwrap();
        assert!(matches!(package.get("files"), Some(Value::Obj(f)) if f.len() == 3));
    }

    #[cfg(windows)]
    #[test]
    fn a_script_runs_beside_its_files_and_is_tracked() {
        let temp = Temp::new("script");
        fs::create_dir_all(temp.root().join("scripts")).unwrap();
        temp.write("in &(1)/fichiers/a.lua", b"a");
        let script = temp.write(
            "in &(1)/go.cmd",
            b"@copy fichiers\\a.lua ..\\root\\scripts\\a.lua >nul\r\n",
        );
        let result = run_and_track(&temp.root(), &script).unwrap();
        assert_eq!(result.exit_code, Some(0), "{result:?}");
        assert_eq!(result.added, ["scripts/a.lua"]);
        assert_eq!(result.package_id, "go");
    }

    #[test]
    fn runtime_libraries_are_not_trackable() {
        for name in [
            "d3d12core.dll",
            "D3D12SDKLayers.dll",
            "sl.common.dll",
            "amd_ags_x64.dll",
            "tequila_native.dll",
        ] {
            for folder in ["", "native/", "mods/", "native/plugins/"] {
                let rel = format!("{folder}{name}");
                assert!(!launcher_trackable(&rel), "{rel}");
            }
        }
        assert!(launcher_trackable("mods/slim.dll"));
    }

    #[test]
    fn a_file_belongs_to_the_last_package_that_wrote_it() {
        let temp = Temp::new("dedup");
        let hash = "aa".repeat(32);
        let files = |rels: &[&str]| -> Vec<(String, String)> {
            rels.iter()
                .map(|rel| ((*rel).to_owned(), hash.clone()))
                .collect()
        };
        let root = temp.root();
        fs::create_dir_all(root.join("ModLibrary")).unwrap();
        let first = files(&["mods/\u{c4}.dll", "mods/keep.dll"]);
        register(&root, "a.exe", "A", first, &[]).unwrap();
        register(&root, "b.exe", "B", files(&["MODS/\u{e4}.DLL"]), &[]).unwrap();
        let state = crate::gui::read_library_state(&root).unwrap();
        let owned = |id: &str| -> Vec<String> {
            match state.get("packages").unwrap().get(id).unwrap().get("files") {
                Some(Value::Obj(files)) => files.iter().map(|(rel, _)| rel.clone()).collect(),
                _ => Vec::new(),
            }
        };
        assert_eq!(owned("a"), ["mods/keep.dll"]);
        assert_eq!(owned("b"), ["MODS/\u{e4}.DLL"]);
    }

    #[test]
    fn backup_keeps_deleted_files_and_drops_unchanged_ones() {
        let temp = Temp::new("backup");
        temp.write("root/plugins/gone.dll", b"gone");
        temp.write("root/plugins/same.dll", b"same");
        temp.write("root/plugins/disabled/off.dll", b"off");
        temp.write("root/mods/old.bak", b"bak");
        let root = temp.root();
        let backup = Backup::take(&root).unwrap();
        let folder = root.join(&backup.folder);
        assert!(folder.join("plugins/same.dll").is_file());
        assert!(!folder.join("plugins/disabled").exists() && !folder.join("mods").exists());
        fs::remove_file(root.join("plugins/gone.dll")).unwrap();
        backup.finish(&root, true, &mut Vec::new());
        assert_eq!(fs::read(folder.join("plugins/gone.dll")).unwrap(), b"gone");
        assert!(!folder.join("plugins/same.dll").exists());

        // Nothing changed: no folder is left.
        let backup = Backup::take(&root).unwrap();
        let mut warnings = Vec::new();
        backup.finish(&root, true, &mut warnings);
        assert!(!root.join(&backup.folder).exists());
        assert!(warnings.is_empty(), "{warnings:?}");
    }

    #[test]
    fn deleting_a_library_is_warned_about() {
        let temp = Temp::new("warn");
        temp.write("root/mods/a.dll", b"a");
        temp.write("root/native/plugins/b.asi", b"b");
        let root = temp.root();
        let backup = Backup::take(&root).unwrap();
        fs::remove_file(root.join("mods/a.dll")).unwrap();
        fs::remove_file(root.join("native/plugins/b.asi")).unwrap();
        let mut warnings = Vec::new();
        backup.finish(&root, true, &mut warnings);
        let path = format!("`{}/`", backup.folder);
        assert!(
            warnings.iter().any(|w| w.contains("`mods/a.dll`")
                && w.contains("`native/plugins/b.asi`")
                && w.contains(&path)),
            "{warnings:?}"
        );
    }

    #[test]
    fn new_plugins_and_scripts_are_mirrored() {
        let temp = Temp::new("mirror");
        temp.write("root/native/scripts/lib/bar.luau", b"old");
        let root = temp.root();
        let backup = Backup::take(&root).unwrap();
        temp.write("root/plugins/foo.asi", b"foo");
        temp.write("root/scripts/lib/bar.luau", b"bar");
        temp.write("root/plugins/own.asi", b"root build");
        temp.write("root/native/plugins/own.asi", b"native build");
        let mut warnings = Vec::new();
        assert_eq!(backup.mirror(&root, &mut warnings), 2, "{warnings:?}");
        backup.finish(&root, true, &mut warnings);
        let read = |rel: &str| fs::read(root.join(rel)).unwrap();
        assert_eq!(read("native/plugins/foo.asi"), b"foo");
        assert_eq!(read("native/scripts/lib/bar.luau"), b"bar");
        assert_eq!(read("native/plugins/own.asi"), b"native build");
        let replaced = format!("{}/native/scripts/lib/bar.luau", backup.folder);
        assert_eq!(read(&replaced), b"old");
    }

    #[test]
    fn protected_files_skipped_in_diff() {
        let temp = Temp::new("protected");
        temp.write("root/tequila.exe", b"game");
        temp.write("root/render.pack", b"pack");
        let before = snapshot(&temp.root()).unwrap();
        temp.write("root/tequila.exe", b"other");
        fs::remove_file(temp.root().join("render.pack")).unwrap();
        temp.write("root/SDL3.dll", b"sdl");
        temp.write("root/mods/saves/slot.json", b"s");
        let changes = diff(&temp.root(), &before).unwrap();
        assert!(changes.added.is_empty(), "{changes:?}");
        assert!(changes.modified.is_empty() && changes.deleted.is_empty());
        let mut guarded = changes.protected;
        guarded.sort();
        assert_eq!(
            guarded,
            [
                ("added", "SDL3.dll".to_owned()),
                ("changed", "tequila.exe".to_owned()),
                ("deleted", "render.pack".to_owned()),
            ]
        );
    }
}
