//! Puts mod files into a Tequila folder, and takes them out again.
//!
//! Sources are untrusted: names are checked, sizes are capped, links are refused, and nothing is ever run; a self-extracting `.exe` is
//! read as the archive it carries, and any other program or script picked on its own is only offered to be run. An install is planned in
//! full first and has no effect while anything is blocked. Every file is written beside its destination under a temporary name and
//! only renamed once all of them are complete; a failed rename puts back what was there. Replaced files are kept in
//! `ModLibrary/replaced/`, and removing moves a file into a `removed/` folder. Whatever changes the folder holds the lock.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sevenz_rust2::{ArchiveEntry, ArchiveReader, Password};
use zip::{CompressionMethod, ZipArchive};

use crate::json::{self, Value, obj, strings};
use crate::{exe_install, pe, scan};

#[derive(Clone, Copy)]
struct Limits {
    files: usize,
    total: u64,
    file: u64,
}

const LIMITS: Limits = Limits {
    files: 100_000,
    total: 4 * 1024 * 1024 * 1024,
    file: 512 * 1024 * 1024,
};
const MAX_DEPTH: usize = 32;
const PENDING: &str = "ModLibrary/pending.json";
const REPLACED: &str = "ModLibrary/replaced";
const RUNNING: &str = "close the game before changing mods";
/// The longest name Windows file systems take, and the path length older programs stop at, both in UTF-16 units.
const MAX_NAME: usize = 255;
const MAX_PATH: usize = 260;
/// Unpacked `.7z` folders older than this were left behind by a run that was killed.
const STALE_STAGING: Duration = Duration::from_secs(24 * 60 * 60);
const SEVEN_Z_MAGIC: [u8; 6] = [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C];
/// What a `.7z` header, and each of its decoder dictionaries, may take.
const SEVEN_Z_MEMORY_KB: usize = 512 * 1024;

/// Files of the game and of Tequila itself, which no mod replaces or removes.
const PROTECTED: [&str; 7] = [
    "render.pack",
    "tequila.exe",
    "tequila_native.dll",
    "tequila-launcher.exe",
    "sdl3.dll",
    "tequila-modhost.dll",
    "tequila_modhost.dll",
];
const ANCHORS: [&str; 4] = ["mods", "plugins", "scripts", "profiles"];
/// Data that mods keep beside themselves. At the top of a package only the first `SETTINGS` of these are taken.
const SUPPORT: [&str; 64] = [
    "ini",
    "json",
    "tsv",
    "toml",
    "cfg",
    "gfx",
    "csv",
    "conf",
    "xml",
    "yaml",
    "yml",
    "txt",
    "dat",
    "bin",
    "dds",
    "png",
    "jpg",
    "jpeg",
    "bmp",
    "tga",
    "ttf",
    "otf",
    "wav",
    "ogg",
    "cso",
    "vian",
    "zdr",
    "ztyp",
    "dgtex",
    "character",
    "awc",
    "ydd",
    "ydr",
    "ytd",
    "yft",
    "ymap",
    "ytyp",
    "ymt",
    "ycd",
    "ypt",
    "rpf",
    "pack",
    "meta",
    "ttpf",
    "costume",
    "zdd",
    "ztd",
    "zbn",
    "zcd",
    "zft",
    "zpt",
    "zvr",
    "zmap",
    "zfd",
    "zmmd",
    "zmt",
    "panim",
    "mp3",
    "flac",
    "opus",
    "rel",
    "webp",
    "shape",
    "dtx",
];
const SETTINGS: usize = 6;
/// What `remove` takes out of a mod folder.
const REMOVABLE: [&str; 11] = [
    "dll", "asi", "lua", "luau", "ini", "json", "gfx", "tsv", "toml", "cfg", "csv",
];
/// Longer prefixes first.
const MOD_FOLDERS: [&str; 6] = [
    "native/mods",
    "native/plugins",
    "native/scripts",
    "mods",
    "plugins",
    "scripts",
];

const INSTALLER: &str = "This is an installer program (.exe). Tequila Mod Tool won't run unknown programs automatically.";
const RUN_EXE: &str = "executable installer — can be run with Snapshot → Diff → Track";
const RUN_SCRIPT: &str = "script installer — can be run with Snapshot → Diff → Track";
const HELPER: &str = "helper program included inside mod folder — review before running";
const PACKED: &str = "Please extract this .rar archive first, then add the folder or files.";
const NOT_X64: &str = "This mod is 32-bit, but Tequila needs 64-bit (x64) mods.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Add,
    Replace,
    Skip,
    Blocked,
    /// An installer program or script: nothing is taken from it unless it is run.
    RunExe,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::Add => "add",
            Action::Replace => "replace",
            Action::Skip => "skip",
            Action::Blocked => "blocked",
            Action::RunExe => "run-exe",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Item {
    pub source: String,
    /// Relative to the root, with forward slashes; empty when the file goes nowhere.
    pub dest: String,
    pub role: &'static str,
    pub action: Action,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct Report {
    pub applied: bool,
    pub items: Vec<Item>,
    pub blockers: Vec<String>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.blockers.is_empty() && self.error.is_none()
    }

    pub fn to_json(&self) -> Value {
        let items = self.items.iter().map(|item| {
            obj([
                ("source", json::str(&item.source)),
                ("dest", json::str(&item.dest)),
                ("role", json::str(item.role)),
                ("action", json::str(item.action.name())),
                ("reason", json::str(&item.reason)),
            ])
        });
        obj([
            ("ok", Value::Bool(self.ok())),
            ("applied", Value::Bool(self.applied)),
            ("items", Value::Arr(items.collect())),
            ("blockers", strings(&self.blockers)),
            ("warnings", strings(&self.warnings)),
            ("error", self.error.as_ref().map_or(Value::Null, json::str)),
        ])
    }

    fn skip(&mut self, source: String, reason: impl Into<String>) {
        self.items.push(Item {
            source,
            dest: String::new(),
            role: "unknown",
            action: Action::Skip,
            reason: reason.into(),
        });
    }

    fn block(&mut self, source: String, dest: String, reason: impl Into<String>) {
        let reason = reason.into();
        self.blockers.push(format!("{source}: {reason}"));
        self.items.push(Item {
            source,
            dest,
            role: "unknown",
            action: Action::Blocked,
            reason,
        });
    }
}

#[derive(Debug)]
pub struct Removal {
    pub removed: String,
    pub backup: String,
    /// Where the identical copy on the other side of `native/` went; empty when there was none.
    pub twin_backup: String,
    /// Copies that were not moved, or that `twin_backup` does not name.
    pub warnings: Vec<String>,
    pub error: Option<String>,
}

impl Removal {
    pub fn ok(&self) -> bool {
        self.error.is_none()
    }

    pub fn to_json(&self) -> Value {
        let mut out = vec![
            ("ok", Value::Bool(self.ok())),
            ("removed", json::str(&self.removed)),
            ("backup", json::str(&self.backup)),
            ("error", self.error.as_ref().map_or(Value::Null, json::str)),
        ];
        if !self.twin_backup.is_empty() {
            out.push(("twin_backup", json::str(&self.twin_backup)));
        }
        if !self.warnings.is_empty() {
            out.push(("warnings", strings(&self.warnings)));
        }
        Value::Obj(out.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }
}

/// Where the bytes of a candidate are.
#[derive(Clone)]
enum Origin {
    Disk(PathBuf),
    Zip { archive: usize, index: usize },
}

struct Candidate {
    source: String,
    /// Which input it came from: package folders do not reach across inputs.
    group: usize,
    parts: Vec<String>,
    size: u64,
    origin: Origin,
    /// Came out of an archive, so `parts` is its path inside that archive.
    archived: bool,
}

#[derive(Default)]
struct Sources {
    archives: Vec<ZipArchive<BufReader<File>>>,
    /// Folders `.7z` archives are unpacked to; removed when this is dropped.
    staging: Vec<Staging>,
    found: Vec<Candidate>,
    seen: usize,
    total: u64,
}

impl Sources {
    fn with_reader<T>(
        &mut self,
        origin: &Origin,
        f: impl FnOnce(&mut dyn Read) -> io::Result<T>,
    ) -> Result<T, String> {
        match origin {
            Origin::Disk(path) => File::open(path)
                .and_then(|mut file| f(&mut file))
                .map_err(|why| why.to_string()),
            Origin::Zip { archive, index } => {
                let mut entry = self.archives[*archive]
                    .by_index(*index)
                    .map_err(|why| why.to_string())?;
                f(&mut entry).map_err(|why| why.to_string())
            }
        }
    }

    fn bytes(&mut self, origin: &Origin, limit: u64) -> Result<Vec<u8>, String> {
        let data = self.with_reader(origin, |reader| {
            let mut data = Vec::new();
            reader.take(limit + 1).read_to_end(&mut data)?;
            Ok(data)
        })?;
        if data.len() as u64 > limit {
            return Err("the file is too large".into());
        }
        Ok(data)
    }

    /// Counts a file against the limits.
    fn count(&mut self, size: u64, limits: Limits) -> Result<(), String> {
        self.seen += 1;
        self.total = self.total.saturating_add(size);
        if self.seen > limits.files {
            Err(format!("more than {} files", limits.files))
        } else if self.total > limits.total {
            Err(format!("more than {} bytes in total", limits.total))
        } else {
            Ok(())
        }
    }

    fn add(
        &mut self,
        report: &mut Report,
        limits: Limits,
        candidate: Candidate,
    ) -> Result<(), String> {
        self.count(candidate.size, limits)?;
        if candidate.size > limits.file {
            let reason = format!("larger than {} bytes", limits.file);
            report.block(candidate.source, String::new(), reason);
        } else {
            self.found.push(candidate);
        }
        Ok(())
    }
}

/// A new private folder below the temporary folder.
struct Staging(PathBuf);

impl Staging {
    fn new() -> io::Result<Staging> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "tq-modtool-7z-{}-{stamp}-{number}",
            std::process::id()
        ));
        fs::create_dir(&path)?;
        Ok(Staging(path))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Why a single name may not be used in a path on Windows.
fn bad_name(name: &str) -> Option<&'static str> {
    let stem = name.split('.').next().unwrap_or("").to_ascii_lowercase();
    let stem = stem.trim_end();
    let numbered = stem.chars().count() == 4
        && (stem.starts_with("com") || stem.starts_with("lpt"))
        && stem.ends_with(|c: char| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³'));
    let reorders = |c| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    if name == ".." {
        Some("`..` in the path")
    } else if name.contains(':') {
        Some("a drive letter or `:` in the path")
    } else if name.chars().any(|c| c.is_control()) {
        Some("a control character in the path")
    } else if name.chars().any(reorders) {
        Some("a character that reorders text in the path")
    } else if name.contains(['<', '>', '"', '|', '?', '*', '/', '\\']) {
        Some("a character Windows does not allow in the path")
    } else if name.ends_with(['.', ' ']) {
        Some("a name ending in a dot or space")
    } else if name.encode_utf16().count() > MAX_NAME {
        Some("a name longer than Windows allows")
    } else if matches!(stem, "con" | "prn" | "aux" | "nul" | "conin$" | "conout$") || numbered {
        Some("a reserved device name in the path")
    } else {
        None
    }
}

/// The parts of a path inside an archive. `.` parts are dropped.
fn entry_parts(name: &str) -> Result<Vec<String>, &'static str> {
    if name.starts_with(['/', '\\']) {
        return Err("an absolute path");
    }
    let name = name.strip_suffix(['/', '\\']).unwrap_or(name);
    let mut parts = Vec::new();
    for part in name.split(['/', '\\']) {
        if part == "." {
            continue;
        }
        if part.is_empty() {
            return Err("an empty name in the path");
        }
        if let Some(why) = bad_name(part) {
            return Err(why);
        }
        parts.push(part.to_owned());
    }
    Ok(parts)
}

pub(crate) fn is_protected(parts: &[String]) -> bool {
    parts.iter().any(|p| p.eq_ignore_ascii_case("saves"))
        || parts
            .last()
            .is_some_and(|name| PROTECTED.contains(&name.to_ascii_lowercase().as_str()))
}

fn has_zip_magic(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && matches!(&magic, b"PK\x03\x04" | b"PK\x05\x06")
}

fn read_zip(
    path: &Path,
    label: &str,
    group: usize,
    limits: Limits,
    sources: &mut Sources,
    report: &mut Report,
) -> Result<(), String> {
    let file = File::open(path).map_err(|why| format!("cannot open {label}: {why}"))?;
    let mut archive = ZipArchive::new(BufReader::new(file))
        .map_err(|why| format!("cannot read {label}: {why}"))?;
    if archive.len() > limits.files {
        return Err(format!("{label} has more than {} entries", limits.files));
    }
    let slot = sources.archives.len();
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|why| format!("cannot read {label}: {why}"))?;
        let name = entry.name().to_owned();
        let source = format!("{label}:{name}");
        let parts = match entry_parts(&name) {
            Ok(parts) => parts,
            Err(why) => {
                report.block(
                    source,
                    String::new(),
                    format!("unsafe archive entry: {why}"),
                );
                continue;
            }
        };
        if entry.is_symlink() {
            report.block(
                source,
                String::new(),
                "unsafe archive entry: a symbolic link",
            );
        } else if entry.is_dir() || parts.is_empty() {
        } else if entry.encrypted() {
            report.block(source, String::new(), "the archive is password protected");
        } else if !matches!(
            entry.compression(),
            CompressionMethod::Stored | CompressionMethod::Deflated
        ) {
            let reason = "packed with a method that is not supported; extract the archive first";
            report.block(source, String::new(), reason);
        } else {
            let candidate = Candidate {
                source,
                group,
                parts,
                size: entry.size(),
                origin: Origin::Zip {
                    archive: slot,
                    index,
                },
                archived: true,
            };
            sources.add(report, limits, candidate)?;
        }
    }
    sources.archives.push(archive);
    Ok(())
}

fn has_7z_magic(path: &Path) -> bool {
    let mut magic = [0u8; 6];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut magic))
        .is_ok()
        && magic == SEVEN_Z_MAGIC
}

/// Whether the attributes of a `.7z` entry make it a link: a Windows reparse point, or the Unix file type that 7-Zip keeps in the
/// high half.
fn link_attributes(attributes: u32) -> bool {
    attributes & 0x400 != 0
        || (attributes & 0x8000 != 0 && (attributes >> 16) & 0o170_000 == 0o120_000)
}

/// Checks every entry, then unpacks the files to a temporary folder under numbers, never under their names. A solid archive can only
/// be read from front to back.
fn read_7z(
    path: &Path,
    label: &str,
    group: usize,
    limits: Limits,
    sources: &mut Sources,
    report: &mut Report,
) -> Result<(), String> {
    let cannot = |why: sevenz_rust2::Error| format!("cannot read {label}: {why}");
    let file = File::open(path).map_err(|why| format!("cannot open {label}: {why}"))?;
    let mut reader = ArchiveReader::new_with_memory_limit(
        BufReader::new(file),
        Password::empty(),
        SEVEN_Z_MEMORY_KB,
    )
    .map_err(cannot)?;
    let archive = reader.archive();
    if archive.files.len() > limits.files {
        return Err(format!("{label} has more than {} entries", limits.files));
    }
    // Entries that are refused are still decoded on the way to later ones, so they count too.
    let declared = archive
        .files
        .iter()
        .filter(|entry| entry.has_stream)
        .fold(0u64, |sum, entry| sum.saturating_add(entry.size));
    if declared > limits.total {
        return Err(format!("more than {} bytes in total", limits.total));
    }
    let staging = Staging::new().map_err(|why| format!("cannot unpack {label}: {why}"))?;
    let folder = staging.0.clone();
    sources.staging.push(staging);

    let mut wanted: HashMap<*const ArchiveEntry, (PathBuf, u64)> = HashMap::new();
    for (index, entry) in archive.files.iter().enumerate() {
        let source = format!("{label}:{}", entry.name);
        let parts = match entry_parts(&entry.name) {
            Ok(parts) => parts,
            Err(why) => {
                report.block(
                    source,
                    String::new(),
                    format!("unsafe archive entry: {why}"),
                );
                continue;
            }
        };
        if entry.has_windows_attributes && link_attributes(entry.windows_attributes) {
            report.block(
                source,
                String::new(),
                "unsafe archive entry: a symbolic link",
            );
        } else if entry.is_anti_item {
            report.block(
                source,
                String::new(),
                "unsafe archive entry: a deletion mark",
            );
        } else if entry.is_directory || parts.is_empty() {
        } else if archive.is_file_encrypted(index) {
            return Err(format!("{label} is password protected"));
        } else {
            let staged = folder.join(index.to_string());
            if entry.size <= limits.file {
                if entry.has_stream {
                    wanted.insert(std::ptr::from_ref(entry), (staged.clone(), entry.size));
                } else {
                    File::create_new(&staged)
                        .map_err(|why| format!("cannot unpack {source}: {why}"))?;
                }
            }
            let candidate = Candidate {
                source,
                group,
                parts,
                size: entry.size,
                origin: Origin::Disk(staged),
                archived: true,
            };
            sources.add(report, limits, candidate)?;
        }
    }
    reader
        .for_each_entries(|entry, data| {
            let Some((to, size)) = wanted.remove(&std::ptr::from_ref(entry)) else {
                return Ok(true);
            };
            let mut file = File::create_new(to)?;
            if io::copy(&mut data.take(size.saturating_add(1)), &mut file)? != size {
                return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
            }
            Ok(true)
        })
        .map_err(cannot)?;
    if !wanted.is_empty() {
        return Err(format!(
            "cannot read {label}: the data of a file is missing"
        ));
    }
    Ok(())
}

/// Lists a program or script that was picked on its own, to be run only when asked for.
fn offer_to_run(path: &Path, reason: &str, report: &mut Report) {
    report.items.push(Item {
        // The whole path, which is what runs it later.
        source: path.to_string_lossy().into_owned(),
        dest: String::new(),
        role: "unknown",
        action: Action::RunExe,
        reason: reason.to_owned(),
    });
}

/// A self-extracting program is unpacked like the archive it carries; any other one is only listed. Neither is run.
fn read_exe(
    path: &Path,
    label: &str,
    group: usize,
    limits: Limits,
    sources: &mut Sources,
    report: &mut Report,
) -> Result<(), String> {
    let Some((kind, offset)) = exe_install::find_sfx(path) else {
        offer_to_run(path, RUN_EXE, report);
        return Ok(());
    };
    let cannot = |why: io::Error| format!("cannot unpack {label}: {why}");
    let mut file = File::open(path).map_err(cannot)?;
    let size = file
        .metadata()
        .map_err(cannot)?
        .len()
        .saturating_sub(offset);
    if size > limits.total {
        return Err(format!("more than {} bytes in total", limits.total));
    }
    let staging = Staging::new().map_err(cannot)?;
    let payload = staging.0.join("payload");
    sources.staging.push(staging);
    file.seek(SeekFrom::Start(offset)).map_err(cannot)?;
    let mut copy = File::create_new(&payload).map_err(cannot)?;
    io::copy(&mut file.take(size), &mut copy).map_err(cannot)?;
    drop(copy);
    report.warnings.push(format!(
        "{label}: self-extracting {kind} archive (unpacked safely without running)"
    ));
    if kind == "7z" {
        read_7z(&payload, label, group, limits, sources, report)
    } else {
        read_zip(&payload, label, group, limits, sources, report)
    }
}

fn walk(
    folder: &Path,
    parts: &[String],
    group: usize,
    limits: Limits,
    sources: &mut Sources,
    report: &mut Report,
) -> Result<(), String> {
    if parts.len() > MAX_DEPTH {
        return Err(format!("folders nested too deeply in {}", folder.display()));
    }
    let cannot = |why: io::Error| format!("cannot list {}: {why}", folder.display());
    let mut entries = fs::read_dir(folder)
        .map_err(cannot)?
        .collect::<io::Result<Vec<_>>>()
        .map_err(cannot)?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let (name, valid) = match entry.file_name().into_string() {
            Ok(name) => (name, true),
            Err(raw) => (raw.to_string_lossy().into_owned(), false),
        };
        let mut parts = parts.to_vec();
        parts.push(name.clone());
        let source = parts.join("/");
        let kind = entry.file_type().map_err(cannot)?;
        if kind.is_symlink() {
            report.skip(source, "links are not followed");
        } else if !valid {
            let reason = "unsafe file name: it is not valid Unicode";
            report.block(source, String::new(), reason);
        } else if let Some(why) = bad_name(&name) {
            report.block(source, String::new(), format!("unsafe file name: {why}"));
        } else if kind.is_dir() {
            walk(&entry.path(), &parts, group, limits, sources, report)?;
        } else {
            let candidate = Candidate {
                source,
                group,
                parts,
                size: entry.metadata().map_err(cannot)?.len(),
                origin: Origin::Disk(entry.path()),
                archived: false,
            };
            sources.add(report, limits, candidate)?;
        }
    }
    Ok(())
}

fn gather(
    inputs: &[PathBuf],
    limits: Limits,
    sources: &mut Sources,
    report: &mut Report,
) -> Result<(), String> {
    for (group, input) in inputs.iter().enumerate() {
        let name = input.file_name().map(|n| n.to_string_lossy().into_owned());
        let label = name.clone().unwrap_or_else(|| input.display().to_string());
        let meta = fs::symlink_metadata(input)
            .map_err(|why| format!("cannot read {}: {why}", input.display()))?;
        if meta.is_symlink() {
            report.block(label, String::new(), "links are not followed");
        } else if meta.is_dir() {
            let parts: Vec<String> = name.into_iter().collect();
            walk(input, &parts, group, limits, sources, report)?;
        } else {
            let extension = scan::extension(&label);
            let seven_zipped = extension == "7z"
                || (!matches!(extension.as_str(), "exe" | "rar") && has_7z_magic(input));
            let zipped = extension == "zip"
                || (!matches!(extension.as_str(), "exe" | "rar") && has_zip_magic(input));
            if extension == "exe" && !is_protected(std::slice::from_ref(&label)) {
                read_exe(input, &label, group, limits, sources, report)?;
            } else if matches!(extension.as_str(), "cmd" | "bat")
                && !is_protected(std::slice::from_ref(&label))
            {
                offer_to_run(input, RUN_SCRIPT, report);
            } else if seven_zipped {
                read_7z(input, &label, group, limits, sources, report)?;
            } else if zipped {
                read_zip(input, &label, group, limits, sources, report)?;
            } else {
                let candidate = Candidate {
                    source: label.clone(),
                    group,
                    parts: vec![label],
                    size: meta.len(),
                    origin: Origin::Disk(input.clone()),
                    archived: false,
                };
                sources.add(report, limits, candidate)?;
            }
        }
    }
    Ok(())
}

fn lower_folders(parts: &[String]) -> Vec<String> {
    parts[..parts.len() - 1]
        .iter()
        .map(|p| p.to_ascii_lowercase())
        .collect()
}

/// The folders that hold a mod itself: support files keep their path below the topmost of these.
fn package_folders(found: &[Candidate]) -> BTreeSet<(usize, Vec<String>)> {
    let mut out = BTreeSet::new();
    for c in found {
        let folders = lower_folders(&c.parts);
        if let Some(at) = folders.iter().position(|f| ANCHORS.contains(&f.as_str())) {
            out.insert((c.group, folders[..at].to_vec()));
        }
        let name = c.parts.last().map_or("", String::as_str);
        if matches!(scan::extension(name).as_str(), "dll" | "asi") {
            out.insert((c.group, folders));
        }
    }
    out
}

struct Planned {
    source: String,
    dest: String,
    role: &'static str,
    origin: Origin,
    size: u64,
    note: &'static str,
    /// Made up for the `native/` folder, so it gives way to a file the package put there itself.
    copy: bool,
}

enum Route {
    To {
        dest: String,
        role: &'static str,
        /// Also written below `native/`, when the root has that folder.
        mirror: bool,
        note: &'static str,
    },
    Skip(&'static str),
}

fn to(dest: String, role: &'static str, mirror: bool, note: &'static str) -> Route {
    Route::To {
        dest,
        role,
        mirror,
        note,
    }
}

/// Whether an `.exe` is a tool that a mod carries in its own folder: at least one folder below `mods`, `plugins` or `scripts`,
/// and not named like the game or an installer.
fn helper_program(parts: &[String]) -> bool {
    let Some(name) = parts.last() else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    let folders = lower_folders(parts);
    let nested = folders
        .iter()
        .position(|f| ANCHORS.contains(&f.as_str()))
        .is_some_and(|at| folders[at] != "profiles" && folders.len() - at >= 2);
    let installer = ["setup", "install", "unins"]
        .iter()
        .any(|word| name.contains(word));
    let game = name == "tequila-native.exe" || PROTECTED.contains(&name.as_str());
    nested && !installer && !game
}

/// Where a file goes. `pe` is given for every `.dll` and `.asi`.
fn route(
    candidate: &Candidate,
    pe: Option<(&pe::Pe, &[u8])>,
    packages: &BTreeSet<(usize, Vec<String>)>,
    vise_core: bool,
) -> Route {
    let parts = &candidate.parts;
    let Some(name) = parts.last() else {
        return Route::Skip("no file name");
    };
    let lower = name.to_ascii_lowercase();
    let extension = scan::extension(name);
    let folders = lower_folders(parts);
    let role = |dest: &str| {
        let folder = dest.split('/').next().unwrap_or("");
        pe.map_or("unknown", |(pe, data)| {
            scan::role(dest, folder, Some(pe), data)
        })
    };

    // These names have one place, wherever the package had them.
    if lower == "enhancedgore.pack" {
        return to("native/EnhancedGore.pack".into(), "pack", false, "");
    }
    if matches!(lower.as_str(), "dxgi.dll" | "d3d12.dll") {
        return to(format!("native/{name}"), "proxy", false, "graphics proxy");
    }
    if lower == "xinput1_4.dll" {
        return to(name.clone(), "proxy", vise_core, "input proxy");
    }
    if matches!(lower.as_str(), "winmm.dll" | "dinput8.dll" | "version.dll") {
        return to(name.clone(), "proxy", false, "loader proxy");
    }
    if matches!(lower.as_str(), "vise_core.dll" | "vicehook.dll") {
        return to(name.clone(), role(name), true, "mod host");
    }

    let binary = matches!(extension.as_str(), "dll" | "asi");
    let script = matches!(extension.as_str(), "lua" | "luau");
    let readme = ["readme", "license", "licence", "changelog"]
        .iter()
        .any(|word| lower.starts_with(word));
    if let Some(at) = folders.iter().position(|f| ANCHORS.contains(&f.as_str())) {
        if readme || extension == "md" {
            return Route::Skip("documentation, not needed by the game");
        }
        let helper = extension == "exe" && helper_program(parts);
        if !(binary || script || helper || SUPPORT.contains(&extension.as_str())) {
            return Route::Skip("not a kind of file that mods use");
        }
        let dest = format!("{}/{}", folders[at], parts[at + 1..].join("/"));
        // A package that spells out `native/` gets exactly that place.
        let explicit = at > 0 && folders[at - 1] == "native";
        let kind = if binary {
            role(&dest)
        } else if script {
            "script"
        } else if folders[at] == "profiles" {
            "profile"
        } else {
            "data"
        };
        let mirror = !explicit && (binary || script);
        let dest = if explicit {
            format!("native/{dest}")
        } else {
            dest
        };
        let note = if helper {
            HELPER
        } else {
            "keeps the package's folders"
        };
        return to(dest, kind, mirror, note);
    }
    if binary {
        let plugin = pe.is_some_and(|(pe, _)| pe.exports.iter().any(|e| e == "vise_plugin_init"));
        let dest = format!("{}/{name}", if plugin { "plugins" } else { "mods" });
        let kind = role(&dest);
        return to(dest, kind, true, if plugin { "plugin" } else { "mod" });
    }
    if script {
        return to(format!("scripts/{name}"), "script", true, "script");
    }
    if lower == "input_icons_truekeys.gfx" {
        return to(format!("mods/{name}"), "ui", false, "button icons");
    }
    if readme || extension == "md" {
        return Route::Skip("documentation, not needed by the game");
    }
    let Some(known) = SUPPORT.iter().position(|&e| e == extension) else {
        return Route::Skip("not a kind of file that mods use");
    };
    // The topmost package folder that holds this file.
    let base = (0..=folders.len())
        .find(|&n| packages.contains(&(candidate.group, folders[..n].to_vec())))
        .unwrap_or(0);
    let kept = &parts[base..];
    if kept.len() == 1 && known >= SETTINGS {
        return Route::Skip("not in a mod's folder, so it is not clear what it belongs to");
    }
    to(
        format!("mods/{}", kept.join("/")),
        "data",
        false,
        "support file of a mod",
    )
}

/// Looks at every part of a destination. `Ok(true)`: a file is there already.
pub(crate) fn destination(root: &Path, dest: &str) -> Result<bool, String> {
    let mut path = root.to_owned();
    let mut parts = dest.split('/').peekable();
    while let Some(part) = parts.next() {
        path.push(part);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(why) => return Err(format!("cannot look at {}: {why}", path.display())),
        };
        if meta.is_symlink() {
            return Err("the destination goes through a link".into());
        }
        let last = parts.peek().is_none();
        if last && meta.is_dir() {
            return Err("a folder is in the way".into());
        }
        if !last && !meta.is_dir() {
            return Err("a file is where a folder is needed".into());
        }
        if last {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn bisect_guard(root: &Path) -> Result<(), String> {
    if root.join(PENDING).exists() {
        return Err("an unfinished mod change is pending; finish it in the launcher first".into());
    }
    if crate::bisect::load(root)?.is_some_and(|state| state.active) {
        return Err("a bisect is running; finish or stop it first".into());
    }
    Ok(())
}

/// Whether the game of this folder is running. A best effort: `false` when it cannot be told.
#[cfg(windows)]
pub(crate) fn game_running(root: &Path) -> bool {
    use std::ffi::{OsString, c_void};
    use std::os::windows::ffi::OsStringExt as _;

    #[repr(C)]
    struct ProcessEntry {
        size: u32,
        usage: u32,
        id: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        name: [u16; 260],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, process: u32) -> *mut c_void;
        fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
        fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry) -> i32;
        fn OpenProcess(access: u32, inherit: i32, id: u32) -> *mut c_void;
        fn QueryFullProcessImageNameW(
            process: *mut c_void,
            flags: u32,
            name: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x0000_1000;

    let Ok(root) = fs::canonicalize(root) else {
        return false;
    };
    let inside = |id: u32| {
        // SAFETY: takes values only.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id) };
        if process.is_null() {
            return false;
        }
        let mut name = vec![0u16; 32 * 1024];
        let mut size = name.len() as u32;
        // SAFETY: `size` is the length of `name`, and the handle is open.
        let found =
            unsafe { QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut size) } != 0;
        // SAFETY: opened above and not used again.
        unsafe { CloseHandle(process) };
        found
            && fs::canonicalize(OsString::from_wide(&name[..size as usize]))
                .is_ok_and(|image| image.starts_with(&root))
    };

    // SAFETY: takes values only.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    // `INVALID_HANDLE_VALUE`.
    if snapshot as isize == -1 {
        return false;
    }
    // SAFETY: the structure is plain numbers, for which zero is a value.
    let mut entry: ProcessEntry = unsafe { std::mem::zeroed() };
    entry.size = size_of::<ProcessEntry>() as u32;
    let mut running = false;
    // SAFETY: the snapshot is open and `entry` says its own size.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
    while more && !running {
        let length = entry.name.iter().position(|&c| c == 0).unwrap_or(0);
        let name = String::from_utf16_lossy(&entry.name[..length]).to_ascii_lowercase();
        running = matches!(name.as_str(), "tequila.exe" | "tequila-native.exe") && inside(entry.id);
        // SAFETY: as for the first one.
        more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
    }
    // SAFETY: opened above and not used again.
    unsafe { CloseHandle(snapshot) };
    running
}

#[cfg(not(windows))]
pub(crate) fn game_running(_root: &Path) -> bool {
    false
}

/// Deletes the unfinished copies below `folder`. Links are not followed.
fn sweep(folder: &Path, depth: usize) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if kind.is_file() && name.starts_with(".tq-install-") && name.ends_with(".tmp") {
            let _ = fs::remove_file(entry.path());
        } else if kind.is_dir() && depth > 0 {
            sweep(&entry.path(), depth - 1);
        }
    }
}

/// Removes what a run that was killed left behind. Only while the lock is held. Replaced files set aside by such a run
/// (`.tq-old-*`) may be the only copy, so they stay.
fn clean_stale(root: &Path) {
    sweep(root, 0);
    for folder in ["native", "mods", "plugins", "scripts", "profiles"] {
        let folder = root.join(folder);
        if fs::symlink_metadata(&folder).is_ok_and(|m| m.is_dir()) {
            sweep(&folder, MAX_DEPTH);
        }
    }
    // The temporary folder is shared with runs in other game folders, so only old ones go.
    let temporary = std::env::temp_dir();
    for entry in fs::read_dir(temporary).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .ok()
            .filter(fs::Metadata::is_dir)
            .and_then(|m| m.modified().ok()?.elapsed().ok())
            .is_some_and(|age| age > STALE_STAGING);
        if old
            && entry
                .file_name()
                .to_string_lossy()
                .starts_with("tq-modtool-7z-")
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// The folders a destination goes through.
fn parents(dest: &str) -> impl Iterator<Item = &str> {
    dest.match_indices('/').map(|(at, _)| &dest[..at])
}

fn plan(
    root: &Path,
    limits: Limits,
    sources: &mut Sources,
    report: &mut Report,
) -> Result<Vec<Planned>, String> {
    let found = std::mem::take(&mut sources.found);
    let packages = package_folders(&found);
    let native = root.join("native").is_dir();
    let vise_core = root.join("vise_core.dll").is_file()
        || found.iter().any(|c| {
            c.parts
                .last()
                .is_some_and(|n| n.eq_ignore_ascii_case("vise_core.dll"))
        });

    let mut planned: Vec<Planned> = Vec::new();
    let mut copies: Vec<Planned> = Vec::new();
    for candidate in &found {
        let source = candidate.source.clone();
        let Some(name) = candidate.parts.last() else {
            continue;
        };
        let extension = scan::extension(name);
        if is_protected(&candidate.parts) {
            let reason = "a file of the game, of Tequila or of your saves; mods never replace it";
            report.block(source, String::new(), reason);
            continue;
        }
        if candidate.archived && candidate.parts.len() <= 2 && matches!(&*extension, "cmd" | "bat")
        {
            report.warnings.push(format!(
                "This archive includes a script installer ({name}) that may configure extra settings or steps. Extract the archive and drop the script onto Add Mod to run it with Snapshot → Diff → Track."
            ));
        }
        match extension.as_str() {
            "exe" if !helper_program(&candidate.parts) => {
                report.block(source, String::new(), INSTALLER);
                continue;
            }
            "rar" => {
                report.block(source, String::new(), PACKED);
                continue;
            }
            "zip" | "7z" => {
                report.skip(source, "an archive inside the package; add it on its own");
                continue;
            }
            _ => {}
        }

        let mut binary = None;
        if matches!(extension.as_str(), "dll" | "asi") {
            let data = sources
                .bytes(&candidate.origin, limits.file)
                .map_err(|why| format!("cannot read {source}: {why}"))?;
            match pe::parse(&data) {
                Some(Ok(pe)) if pe.arch == pe::Arch::X64 => binary = Some((pe, data)),
                Some(Ok(pe)) if pe.arch == pe::Arch::X86 => {
                    report.block(source, String::new(), NOT_X64);
                    continue;
                }
                Some(Ok(_)) => {
                    report.block(source, String::new(), "not built for 64-bit (x64) Windows");
                    continue;
                }
                _ => {
                    report.block(source, String::new(), "not a working program library");
                    continue;
                }
            }
        }

        let pe = binary.as_ref().map(|(pe, data)| (pe, data.as_slice()));
        match route(candidate, pe, &packages, vise_core) {
            Route::Skip(why) => report.skip(source, why),
            Route::To {
                dest,
                role,
                mirror,
                note,
            } => {
                let copy = (mirror && native && !dest.starts_with("native/")).then(|| Planned {
                    source: source.clone(),
                    dest: format!("native/{dest}"),
                    role,
                    origin: candidate.origin.clone(),
                    size: candidate.size,
                    note: "copy for the native folder",
                    copy: true,
                });
                if note == HELPER {
                    report.warnings.push(format!("{source}: {HELPER}"));
                }
                planned.push(Planned {
                    source,
                    dest,
                    role,
                    origin: candidate.origin.clone(),
                    size: candidate.size,
                    note,
                    copy: false,
                });
                copies.extend(copy);
            }
        }
    }

    planned.append(&mut copies);

    let mut taken: HashMap<String, Origin> = HashMap::new();
    let mut folders: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    let mut total = 0u64;
    for file in planned {
        let parts: Vec<String> = file.dest.split('/').map(str::to_owned).collect();
        if is_protected(&parts) {
            let reason = "the destination is protected";
            report.block(file.source, file.dest, reason);
            continue;
        }
        let key = file.dest.to_lowercase();
        if let Some(first) = taken.get(&key).cloned() {
            if file.copy {
                let reason = format!("the package has its own {}", file.dest);
                report.skip(file.source, reason);
                continue;
            }
            let same =
                sources.bytes(&first, limits.file)? == sources.bytes(&file.origin, limits.file)?;
            if same {
                report.skip(
                    file.source,
                    format!("the same file already goes to {}", file.dest),
                );
            } else {
                let reason = "two different files would go to the same place";
                report.block(file.source, file.dest, reason);
            }
            continue;
        }
        if folders.contains(&key) || parents(&key).any(|folder| taken.contains_key(folder)) {
            let reason = "the package needs a file and a folder of the same name";
            report.block(file.source, file.dest, reason);
            continue;
        }
        folders.extend(parents(&key).map(str::to_owned));
        taken.insert(key, file.origin.clone());
        let exists = match destination(root, &file.dest) {
            Ok(exists) => exists,
            Err(why) => {
                report.block(file.source, file.dest, why);
                continue;
            }
        };
        total = total.saturating_add(file.size);
        let full = root.join(&file.dest);
        if full.to_string_lossy().encode_utf16().count() > MAX_PATH {
            report.warnings.push(format!(
                "`{}` makes a path longer than {MAX_PATH} characters, which some programs cannot open",
                file.dest
            ));
        }
        if exists {
            report.warnings.push(format!(
                "`{}` already exists and will be replaced",
                file.dest
            ));
        }
        report.items.push(Item {
            source: file.source.clone(),
            dest: file.dest.clone(),
            role: file.role,
            action: if exists { Action::Replace } else { Action::Add },
            reason: file.note.to_owned(),
        });
        out.push(file);
    }
    if total > limits.total {
        return Err(format!("more than {} bytes in total", limits.total));
    }
    Ok(out)
}

/// Creates a new file under a name nothing else has.
fn temporary(folder: &Path, number: usize) -> io::Result<(PathBuf, File)> {
    let mut attempt = 0;
    loop {
        let path = folder.join(format!(
            ".tq-install-{}-{number}-{attempt}.tmp",
            std::process::id()
        ));
        match File::options().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => attempt += 1,
            Err(why) => return Err(why),
        }
    }
}

/// Creates the missing folders down to `folder` and notes them, outermost first.
fn create_folders(folder: &Path, made: &mut Vec<PathBuf>) -> io::Result<()> {
    let missing: Vec<&Path> = folder.ancestors().take_while(|p| !p.exists()).collect();
    for path in missing.into_iter().rev() {
        fs::create_dir(path)?;
        made.push(path.to_owned());
    }
    Ok(())
}

/// Reads every planned file through, so that a preview finds damaged data.
fn read_through(files: &[Planned], limits: Limits, sources: &mut Sources) -> Result<(), String> {
    for planned in files {
        let failed = |why: String| format!("cannot read {}: {why}", planned.source);
        let read = sources
            .with_reader(&planned.origin, |reader| {
                io::copy(&mut reader.take(limits.file + 1), &mut io::sink())
            })
            .map_err(failed)?;
        if read > limits.file {
            return Err(failed("larger than the size limit".into()));
        }
    }
    Ok(())
}

/// A file that has been, or is being, put in place.
struct Swapped<'a> {
    target: PathBuf,
    /// Where the file that was there waits.
    old: Option<PathBuf>,
    placed: bool,
    dest: &'a str,
}

/// Renames every staged file into place, setting aside what is there. `swapped` says how far it came.
fn swap_in<'a>(
    staged: &[(PathBuf, PathBuf, &'a str)],
    swapped: &mut Vec<Swapped<'a>>,
) -> Result<(), String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    for (number, (from, to, dest)) in staged.iter().enumerate() {
        let failed = |why: io::Error| {
            format!("cannot put {dest} in place: {why}. Close the game and try again")
        };
        let old = match fs::symlink_metadata(to) {
            Ok(_) => {
                let name = format!(".tq-old-{}-{stamp}-{number}", std::process::id());
                let old = to.with_file_name(name);
                fs::rename(to, &old).map_err(failed)?;
                Some(old)
            }
            Err(why) if why.kind() == io::ErrorKind::NotFound => None,
            Err(why) => return Err(failed(why)),
        };
        swapped.push(Swapped {
            target: to.clone(),
            old,
            placed: false,
            dest,
        });
        fs::rename(from, to).map_err(failed)?;
        if let Some(last) = swapped.last_mut() {
            last.placed = true;
        }
    }
    Ok(())
}

/// Undoes [`swap_in`], newest first, and returns what could not be undone.
fn put_back(swapped: &[Swapped]) -> Vec<String> {
    let mut failures = Vec::new();
    for file in swapped.iter().rev() {
        match &file.old {
            Some(old) => {
                if let Err(why) = fs::rename(old, &file.target) {
                    failures.push(format!(
                        "could not restore {}: {why}; the previous file is at {}",
                        file.dest,
                        old.display()
                    ));
                }
            }
            None if file.placed => {
                if let Err(why) = fs::remove_file(&file.target) {
                    failures.push(format!("could not remove the new {}: {why}", file.dest));
                }
            }
            None => {}
        }
    }
    failures
}

/// Moves the files that were replaced to `ModLibrary/replaced/<stamp>/`.
fn keep_replaced(root: &Path, swapped: &[Swapped], warnings: &mut Vec<String>) {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut folder = format!("{REPLACED}/{stamp}");
    let mut number = 1;
    while root.join(&folder).exists() {
        number += 1;
        folder = format!("{REPLACED}/{stamp}-{number}");
    }
    for file in swapped {
        let Some(old) = &file.old else {
            continue;
        };
        let backup = format!("{folder}/{}", file.dest);
        let moved = destination(root, &backup).and_then(|_| {
            let to = root.join(&backup);
            let parent = to.parent().ok_or("no parent folder")?;
            fs::create_dir_all(parent)
                .and_then(|()| fs::rename(old, &to))
                .map_err(|why| why.to_string())
        });
        if let Err(why) = moved {
            warnings.push(format!(
                "the previous {} could not be moved to {backup} ({why}); it is at {}",
                file.dest,
                old.display()
            ));
        }
    }
}

/// Writes every file under a temporary name first, so that a failure leaves the folder as it was.
fn write_all(
    root: &Path,
    files: &[Planned],
    limits: Limits,
    sources: &mut Sources,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let mut made = Vec::new();
    let mut staged: Vec<(PathBuf, PathBuf, &str)> = Vec::new();
    let mut total = 0u64;
    let mut stage = || -> Result<(), String> {
        for (number, planned) in files.iter().enumerate() {
            let dest = &planned.dest;
            let failed = |why: String| format!("cannot write {dest}: {why}");
            let target = root.join(dest);
            let folder = target.parent().ok_or_else(|| failed("no folder".into()))?;
            create_folders(folder, &mut made).map_err(|why| failed(why.to_string()))?;
            let (path, mut file) =
                temporary(folder, number).map_err(|why| failed(why.to_string()))?;
            staged.push((path, target, dest));
            let written = sources
                .with_reader(&planned.origin, |reader| {
                    let written = io::copy(&mut reader.take(limits.file + 1), &mut file)?;
                    file.flush()?;
                    file.sync_all()?;
                    Ok(written)
                })
                .map_err(failed)?;
            total = total.saturating_add(written);
            if written > limits.file || total > limits.total {
                return Err(failed("larger than the size limit".into()));
            }
        }
        Ok(())
    };
    let mut swapped = Vec::new();
    let result = stage().and_then(|()| swap_in(&staged, &mut swapped));
    match result {
        Ok(()) => {
            keep_replaced(root, &swapped, warnings);
            Ok(())
        }
        Err(mut why) => {
            for failure in put_back(&swapped) {
                why = format!("{why}; {failure}");
            }
            // Only what this run created; a folder with something in it stays.
            for (temporary, _, _) in &staged {
                let _ = fs::remove_file(temporary);
            }
            for folder in made.iter().rev() {
                let _ = fs::remove_dir(folder);
            }
            Err(why)
        }
    }
}

fn install_within(root: &Path, inputs: &[PathBuf], apply: bool, limits: Limits) -> Report {
    let mut report = Report::default();
    let run = |report: &mut Report| -> Result<(), String> {
        if !root.is_dir() {
            return Err(format!("{} is not a folder", root.display()));
        }
        let _lock = if apply {
            Some(crate::bisect::lock(root)?)
        } else {
            None
        };
        bisect_guard(root)?;
        if apply {
            if game_running(root) {
                return Err(RUNNING.into());
            }
            clean_stale(root);
        }
        let mut sources = Sources::default();
        gather(inputs, limits, &mut sources, report)?;
        let files = plan(root, limits, &mut sources, report)?;
        if !apply {
            read_through(&files, limits, &mut sources)?;
        }
        if files.is_empty() {
            if !report.items.iter().any(|i| i.action == Action::RunExe) {
                report.warnings.push("nothing to install".into());
            }
        } else if apply && report.blockers.is_empty() {
            write_all(root, &files, limits, &mut sources, &mut report.warnings)?;
            report.applied = true;
        }
        Ok(())
    };
    if let Err(why) = run(&mut report) {
        report.error = Some(why);
    }
    report
}

/// Plans where the files of `inputs` go in `root`, and writes them if `apply` is set and nothing is blocked.
pub fn install(root: &Path, inputs: &[PathBuf], apply: bool) -> Report {
    install_within(root, inputs, apply, LIMITS)
}

/// A file of a mod folder that `remove` may move, as `(mod folder, name)`.
fn mod_file(path: &str) -> Result<(&'static str, &str), String> {
    let refuse = |why: &str| Err(format!("{path}: {why}"));
    let parts = match entry_parts(path) {
        Ok(parts) if parts.join("/") == path => parts,
        Ok(_) => return refuse("not a plain relative path"),
        Err(why) => return refuse(why),
    };
    if is_protected(&parts) {
        return refuse("a protected file");
    }
    let lower = path.to_ascii_lowercase();
    let folder = MOD_FOLDERS
        .into_iter()
        .find(|f| lower.strip_prefix(f).is_some_and(|r| r.starts_with('/')));
    let Some(folder) = folder else {
        return refuse("not in a mod folder");
    };
    if parts.iter().any(|p| p.eq_ignore_ascii_case("removed")) {
        return refuse("already removed");
    }
    if !REMOVABLE.contains(&scan::extension(path).as_str()) {
        return refuse("not a mod file");
    }
    Ok((folder, scan::file_name(path)))
}

/// Moves one file into the `removed` folder of its mod folder, and returns where it went.
fn set_aside(root: &Path, path: &str) -> Result<String, String> {
    let (folder, name) = mod_file(path)?;
    let removed = format!("{}/removed", &path[..folder.len()]);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut backup = format!("{removed}/{stamp}-{name}");
    let mut number = 1;
    while destination(root, &backup)? {
        number += 1;
        backup = format!("{removed}/{stamp}-{number}-{name}");
    }
    fs::create_dir_all(root.join(&removed))
        .and_then(|()| fs::rename(root.join(path), root.join(&backup)))
        .map_err(|why| format!("cannot move {path}: {why}. Close the game and try again"))?;
    Ok(backup)
}

/// Where an identical copy of `path` may sit: across `native/`, whether switched on or off.
fn twins(path: &str) -> Vec<String> {
    let other = match path.get(..7) {
        Some(start) if start.eq_ignore_ascii_case("native/") => path[7..].to_owned(),
        _ => format!("native/{path}"),
    };
    let Some((mut folder, name)) = other.rsplit_once('/') else {
        return vec![other];
    };
    if let Some((above, last)) = folder.rsplit_once('/')
        && (last.eq_ignore_ascii_case("disabled") || last.eq_ignore_ascii_case(".disabled"))
    {
        folder = above;
    }
    ["", "disabled/", ".disabled/"]
        .iter()
        .map(|off| format!("{folder}/{off}{name}"))
        .collect()
}

#[derive(Debug, Default)]
struct Removed {
    backup: String,
    twin_backup: String,
    warnings: Vec<String>,
}

fn remove_checked(root: &Path, path: &str) -> Result<Removed, String> {
    if !root.is_dir() {
        return Err(format!("{} is not a folder", root.display()));
    }
    let _lock = crate::bisect::lock(root)?;
    bisect_guard(root)?;
    if game_running(root) {
        return Err(RUNNING.into());
    }
    mod_file(path)?;
    if !destination(root, path)? {
        return Err(format!("{path}: there is no such file"));
    }
    let read = |p: &str| fs::read(root.join(p)).map_err(|why| format!("cannot read {p}: {why}"));
    let mut done = Removed::default();
    let mut same = Vec::new();
    for twin in twins(path) {
        if !destination(root, &twin)? {
            continue;
        }
        if read(path)? == read(&twin)? {
            same.push(twin);
        } else {
            done.warnings.push(format!(
                "{twin} differs from {path} and was left in place; remove it separately if the game should not load it"
            ));
        }
    }
    done.backup = set_aside(root, path)?;
    let mut moved = vec![(path.to_owned(), done.backup.clone())];
    for twin in same {
        match set_aside(root, &twin) {
            Ok(backup) => {
                if done.twin_backup.is_empty() {
                    done.twin_backup = backup.clone();
                } else {
                    done.warnings.push(format!("{twin} was moved to {backup}"));
                }
                moved.push((twin, backup));
            }
            // All or nothing.
            Err(mut why) => {
                for (from, backup) in moved.iter().rev() {
                    if let Err(back) = fs::rename(root.join(backup), root.join(from)) {
                        why = format!("{why}; {from} stays in {backup}: {back}");
                    }
                }
                return Err(why);
            }
        }
    }
    Ok(done)
}

/// Takes a mod file, and identical copies of it on the other side of `native/`, out of the game.
pub fn remove(root: &Path, rel_path: &str) -> Removal {
    let path = rel_path.replace('\\', "/");
    match remove_checked(root, &path) {
        Ok(done) => {
            // On stderr, so that `--json` output stays clean.
            for warning in &done.warnings {
                eprintln!("warning: {warning}");
            }
            Removal {
                removed: path,
                backup: done.backup,
                twin_backup: done.twin_backup,
                warnings: done.warnings,
                error: None,
            }
        }
        Err(why) => Removal {
            removed: String::new(),
            backup: String::new(),
            twin_backup: String::new(),
            warnings: Vec::new(),
            error: Some(why),
        },
    }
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
            let path = std::env::temp_dir()
                .join(format!("tq-modtool-install-{name}-{}", std::process::id()));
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

        fn zip(&self, name: &str, files: &[(&str, &[u8])]) -> PathBuf {
            let path = self.0.join(name);
            let mut zip = ZipWriter::new(File::create(&path).unwrap());
            for (entry, data) in files {
                zip.start_file(*entry, SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(data).unwrap();
            }
            zip.finish().unwrap();
            path
        }

        /// Every file below the root, sorted.
        fn files(&self) -> Vec<String> {
            fn list(base: &Path, folder: &Path, out: &mut Vec<String>) {
                for entry in fs::read_dir(folder).unwrap().flatten() {
                    if entry.path().is_dir() {
                        list(base, &entry.path(), out);
                    } else if entry.file_name() != ".modtool.lock" {
                        let path = entry.path();
                        let path = path.strip_prefix(base).unwrap();
                        out.push(path.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            let mut out = Vec::new();
            list(&self.root(), &self.root(), &mut out);
            out.sort();
            out
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn dll(exports: &[&str]) -> Vec<u8> {
        sample::build(&sample::Spec {
            exports,
            ..Default::default()
        })
    }

    fn dest_of<'a>(report: &'a Report, source_end: &str) -> &'a str {
        let item = report.items.iter().find(|i| i.source.ends_with(source_end));
        &item.unwrap().dest
    }

    #[test]
    fn zip_slip_and_links_are_refused() {
        let temp = Temp::new("slip");
        for (n, entry) in [
            "../evil.dll",
            "a/../../evil.ini",
            "/abs.ini",
            "\\abs.ini",
            "C:/evil.ini",
            "a\u{1}.ini",
            "nul.ini",
        ]
        .into_iter()
        .enumerate()
        {
            let zip = temp.zip(&format!("{n}.zip"), &[(entry, b"x"), ("ok.ini", b"y")]);
            let report = install(&temp.root(), &[zip], true);
            assert!(!report.ok() && !report.applied, "{entry:?}");
        }
        let path = temp.0.join("link.zip");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        zip.add_symlink("mods/link.ini", "elsewhere", SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
        assert!(!install(&temp.root(), &[path], true).ok());
        assert!(temp.files().is_empty());
        assert!(!temp.0.join("evil.dll").exists());
    }

    #[test]
    fn friendly_blockers() {
        let temp = Temp::new("blockers");
        let x86 = sample::build(&sample::Spec {
            machine: 0x14c,
            ..Default::default()
        });
        for (name, data, message) in [
            ("old.dll", x86.as_slice(), NOT_X64),
            ("old.asi", x86.as_slice(), NOT_X64),
            ("mod.rar", b"Rar!".as_slice(), PACKED),
        ] {
            let file = temp.write(name, data);
            let report = install(&temp.root(), &[file], true);
            assert!(!report.ok() && !report.applied, "{name}");
            assert_eq!(report.items[0].action, Action::Blocked);
            assert_eq!(report.items[0].reason, message);
        }
        assert!(temp.files().is_empty());
    }

    #[test]
    fn a_program_is_offered_to_be_run_and_the_game_is_not() {
        let temp = Temp::new("program");
        let setup = temp.write("setup.exe", b"MZ");
        let report = install(&temp.root(), &[setup], true);
        assert!(report.ok() && !report.applied, "{report:?}");
        assert_eq!(report.items[0].action, Action::RunExe);
        assert_eq!(report.items[0].reason, RUN_EXE);
        assert!(Path::new(&report.items[0].source).is_file());
        let zip = temp.zip("p.zip", &[("setup.exe", b"MZ")]);
        let report = install(&temp.root(), &[zip], true);
        assert_eq!(report.items[0].reason, INSTALLER);
        let game = temp.write("tequila.exe", b"MZ");
        assert!(!install(&temp.root(), &[game], true).ok());
        assert!(temp.files().is_empty());
    }

    #[test]
    fn modern_asset_files_are_installed() {
        let temp = Temp::new("assets");
        let files = [
            "mods/MyMod/a.vian",
            "mods/MyMod/b.zdr",
            "native/mods/MyMod/c.ztyp",
            "plugins/MyMod/d.dgtex",
            "scripts/MyMod/e.character",
        ];
        let zip = temp.zip("a.zip", &files.map(|name| (name, b"x".as_slice())));
        let report = install(&temp.root(), &[zip], true);
        assert!(report.applied, "{report:?}");
        assert!(report.items.iter().all(|i| i.action == Action::Add));
        let mut expected = files.to_vec();
        expected.sort_unstable();
        assert_eq!(temp.files(), expected);
    }

    #[test]
    fn costume_mod_files_are_installed() {
        let temp = Temp::new("costume");
        let files = [
            "mods/doom/doom.costume",
            "mods/doom/doom_body.ttpf",
            "mods/doom/doom_open.costume",
            "mods/doom/skin0.shape",
            "mods/doom/tex.dtx",
        ];
        let zip = temp.zip("doom.zip", &files.map(|name| (name, b"x".as_slice())));
        let report = install(&temp.root(), &[zip], true);
        assert!(report.applied, "{report:?}");
        assert!(report.items.iter().all(|i| i.action == Action::Add));
        assert_eq!(temp.files(), files);
    }

    #[test]
    fn a_helper_program_is_copied_and_an_installer_is_not() {
        let temp = Temp::new("helper");
        let zip = temp.zip("h.zip", &[("mods/MyMod/loader/helper.exe", b"MZ")]);
        let report = install(&temp.root(), &[zip], true);
        assert!(report.applied, "{report:?}");
        assert_eq!(report.items[0].reason, HELPER);
        assert!(report.warnings.iter().any(|w| w.ends_with(HELPER)));
        assert_eq!(temp.files(), ["mods/MyMod/loader/helper.exe"]);
        for name in [
            "setup.exe",
            "helper.exe",
            "mods/helper.exe",
            "mods/MyMod/setup.exe",
            "mods/MyMod/Installer.exe",
            "mods/MyMod/uninstall.exe",
            "mods/MyMod/tequila.exe",
            "mods/MyMod/tequila-launcher.exe",
            "mods/MyMod/tequila-native.exe",
        ] {
            let zip = temp.zip("b.zip", &[(name, b"MZ")]);
            let report = install(&temp.root(), &[zip], true);
            assert!(!report.ok() && !report.applied, "{name}");
            assert_eq!(report.items[0].action, Action::Blocked, "{name}");
        }
    }

    #[test]
    fn a_loose_script_is_offered_to_be_run() {
        let temp = Temp::new("script");
        for name in ["go.cmd", "go.BAT"] {
            let script = temp.write(name, b"@echo off");
            let report = install(&temp.root(), std::slice::from_ref(&script), true);
            assert!(report.ok() && !report.applied, "{report:?}");
            assert_eq!(report.items[0].action.name(), "run-exe");
            assert_eq!(report.items[0].reason, RUN_SCRIPT);
            assert!(report.warnings.is_empty(), "{report:?}");
            let info = exe_install::inspect(&script).unwrap();
            assert_eq!((info.kind, info.arch), ("script", "script"));
        }
        let zip = temp.zip(
            "s.zip",
            &[("Pack/go.cmd", b"@echo off"), ("Pack/a/b/deep.bat", b"x")],
        );
        let report = install(&temp.root(), &[zip], false);
        assert_eq!(report.warnings.len(), 2, "{report:?}");
        assert!(report.warnings[0].contains("script installer (go.cmd)"));
        assert_eq!(report.warnings[1], "nothing to install");
        assert!(temp.files().is_empty());
    }

    #[test]
    fn a_self_extracting_7z_is_installed() {
        let temp = Temp::new("sfx7z");
        let mut data = sample::build(&sample::Spec::default());
        data.extend_from_slice(SEVEN_Z);
        let exe = temp.write("pack.exe", &data);
        let report = install(&temp.root(), &[exe], true);
        assert!(report.applied, "{report:?}");
        assert_eq!(temp.files(), ["scripts/menu.luau", "scripts/two.lua"]);
    }

    /// Written by `tar --format=7zip`: `Pack/menu.luau` holds `one`, `Pack/scripts/two.lua` holds `two`.
    const SEVEN_Z: &[u8] = &[
        0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c, 0x00, 0x03, 0xe7, 0xa4, 0xc3, 0xbe, 0xa8, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x22, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc5, 0x48,
        0xe9, 0x96, 0x00, 0x37, 0x9b, 0x88, 0xd4, 0xaa, 0xe9, 0x69, 0x9a, 0x3c, 0x3a, 0xff, 0xfd,
        0xa1, 0xc0, 0x00, 0x00, 0x00, 0x81, 0x33, 0x07, 0xae, 0x0f, 0xce, 0xf2, 0xb2, 0x0c, 0x07,
        0xc8, 0x43, 0x80, 0x83, 0x81, 0x5b, 0xff, 0xac, 0x76, 0xcf, 0x78, 0x3f, 0x0e, 0x5b, 0xdd,
        0xf3, 0x4e, 0x39, 0x37, 0xc3, 0x58, 0x9d, 0xe9, 0x59, 0xc9, 0x87, 0x35, 0x23, 0x6e, 0x55,
        0xa4, 0x1c, 0x02, 0xb9, 0x44, 0x6b, 0x5d, 0xe5, 0x06, 0x6f, 0x3c, 0xaa, 0xd0, 0x74, 0x9b,
        0xcf, 0x94, 0x52, 0x40, 0x27, 0x99, 0xfe, 0xb7, 0x63, 0x84, 0x35, 0x2b, 0x53, 0x57, 0x12,
        0xcb, 0x3b, 0xd9, 0x23, 0xee, 0xcd, 0x10, 0xee, 0x65, 0x8a, 0x2b, 0xa4, 0x25, 0x70, 0x3c,
        0x71, 0xff, 0x3d, 0xcd, 0xc0, 0x1e, 0x70, 0x43, 0xd0, 0xc5, 0x2f, 0xb3, 0x46, 0xae, 0x38,
        0x46, 0xd1, 0x45, 0x83, 0xd6, 0x92, 0x57, 0x0f, 0x59, 0x39, 0x9f, 0x8f, 0xb5, 0xaa, 0x92,
        0xe1, 0x00, 0xac, 0xcd, 0x3e, 0x0f, 0xf9, 0x73, 0xbb, 0x67, 0x64, 0x58, 0xef, 0x3e, 0x82,
        0x79, 0xf1, 0xd0, 0xe9, 0xd6, 0x00, 0xfe, 0x52, 0x93, 0x62, 0xdd, 0x46, 0x62, 0x4d, 0x1f,
        0xff, 0xfe, 0xda, 0xdc, 0x00, 0x17, 0x06, 0x10, 0x01, 0x09, 0x80, 0x98, 0x00, 0x07, 0x0b,
        0x01, 0x00, 0x01, 0x23, 0x03, 0x01, 0x01, 0x05, 0x5d, 0x00, 0x00, 0x80, 0x00, 0x0c, 0x81,
        0x21, 0x0a, 0x01, 0xe4, 0xfe, 0x36, 0x23, 0x00, 0x00,
    ];

    #[test]
    fn a_7z_archive_is_installed() {
        let temp = Temp::new("seven");
        // Found by its magic, whatever it is called.
        for name in ["pack.7z", "pack.bin"] {
            let file = temp.write(name, SEVEN_Z);
            assert!(has_7z_magic(&file));
            let report = install(&temp.root(), &[file], false);
            assert!(report.ok(), "{:?} {:?}", report.blockers, report.error);
            assert_eq!(dest_of(&report, "menu.luau"), "scripts/menu.luau");
            assert_eq!(dest_of(&report, "two.lua"), "scripts/two.lua");
        }
        let report = install(&temp.root(), &[temp.0.join("pack.7z")], true);
        assert!(report.applied, "{:?}", report.error);
        assert_eq!(temp.files(), ["scripts/menu.luau", "scripts/two.lua"]);
        assert_eq!(
            fs::read(temp.root().join("scripts/two.lua")).unwrap(),
            b"two"
        );
    }

    #[test]
    fn bad_7z_archives_and_links_are_refused() {
        let temp = Temp::new("bad7z");
        for (name, data) in [
            ("short.7z", &SEVEN_Z[..2]),
            ("signature.7z", &SEVEN_Z[..6]),
            ("truncated.7z", &SEVEN_Z[..SEVEN_Z.len() - 10]),
            (
                "text.7z",
                b"not an archive at all, only some text".as_slice(),
            ),
        ] {
            let file = temp.write(name, data);
            assert_eq!(
                has_7z_magic(&file),
                data.starts_with(&SEVEN_Z_MAGIC),
                "{name}"
            );
            let report = install(&temp.root(), &[file], true);
            assert!(!report.ok() && !report.applied, "{name}");
            let error = report.error.unwrap();
            assert!(error.starts_with(&format!("cannot read {name}")), "{error}");
        }
        assert!(temp.files().is_empty());
        for path in ["../a", "a/../b", "C:/a", "a\0b", "/a"] {
            assert!(entry_parts(path).is_err(), "{path:?}");
        }
        assert!(link_attributes(0x400));
        assert!(link_attributes(0x8000 | (0o120_777 << 16)));
        assert!(!link_attributes(0x20));
        assert!(!link_attributes(0x8020 | (0o100_644 << 16)));
    }

    #[test]
    fn protected_files_are_refused() {
        let temp = Temp::new("protected");
        for name in [
            "render.pack",
            "tequila.exe",
            "Tequila_Native.dll",
            "tequila-launcher.exe",
            "SDL3.dll",
            "saves/slot.json",
        ] {
            let zip = temp.zip("p.zip", &[(name, b"x"), ("ok.ini", b"y")]);
            let report = install(&temp.root(), &[zip], true);
            assert!(!report.ok(), "{name}");
            assert_eq!(
                report
                    .items
                    .iter()
                    .filter(|i| i.action == Action::Blocked)
                    .count(),
                1
            );
        }
        assert!(temp.files().is_empty());
    }

    #[test]
    fn files_are_routed_and_a_dry_run_writes_nothing() {
        let temp = Temp::new("route");
        let plain = dll(&[]);
        let plugin = dll(&["vise_plugin_init"]);
        let zip = temp.zip(
            "pack.zip",
            &[
                ("Wrap/EnhancedGore.pack", b"g"),
                ("Wrap/dxgi.dll", &plain),
                ("Wrap/winmm.dll", &plain),
                ("Wrap/plug.dll", &plugin),
                ("Wrap/homestead.dll", &plain),
                ("Wrap/Homestead/natives.tsv", b"n"),
                ("Wrap/menu.luau", b"l"),
                ("Wrap/README.txt", b"r"),
                ("Other/scripts/deep/a.lua", b"a"),
            ],
        );
        let report = install(&temp.root(), &[zip], false);
        assert!(report.ok() && !report.applied, "{:?}", report.blockers);
        for (source, dest) in [
            ("EnhancedGore.pack", "native/EnhancedGore.pack"),
            ("dxgi.dll", "native/dxgi.dll"),
            ("winmm.dll", "winmm.dll"),
            ("plug.dll", "plugins/plug.dll"),
            ("homestead.dll", "mods/homestead.dll"),
            ("natives.tsv", "mods/Homestead/natives.tsv"),
            ("menu.luau", "scripts/menu.luau"),
            ("a.lua", "scripts/deep/a.lua"),
            ("README.txt", ""),
        ] {
            assert_eq!(dest_of(&report, source), dest, "{source}");
        }
        assert!(temp.files().is_empty());
        assert!(!temp.root().join("mods").exists());
    }

    #[test]
    fn apply_copies_mirrors_and_replaces() {
        let temp = Temp::new("apply");
        temp.write("root/native/keep.txt", b"k");
        temp.write("root/scripts/menu.luau", b"old and longer");
        let script = temp.write("in/menu.luau", b"new");
        let report = install(&temp.root(), std::slice::from_ref(&script), true);
        assert!(report.ok() && report.applied, "{:?}", report.error);
        assert_eq!(report.items[0].action, Action::Replace);
        assert_eq!(report.items[1].action, Action::Add);
        assert_eq!(report.warnings.len(), 1);
        let files = temp.files();
        assert!(files[0].starts_with("ModLibrary/replaced/"), "{files:?}");
        assert!(files[0].ends_with("/scripts/menu.luau"), "{files:?}");
        assert_eq!(
            files[1..],
            [
                "native/keep.txt",
                "native/scripts/menu.luau",
                "scripts/menu.luau"
            ]
        );
        assert_eq!(
            fs::read(temp.root().join("scripts/menu.luau")).unwrap(),
            b"new"
        );
    }

    #[test]
    fn a_folder_is_installed_and_clashes_are_refused() {
        let temp = Temp::new("folder");
        temp.write("in/Homestead/natives.tsv", b"n");
        let report = install(&temp.root(), &[temp.0.join("in/Homestead")], true);
        assert!(report.applied, "{:?}", report.blockers);
        assert_eq!(temp.files(), ["mods/Homestead/natives.tsv"]);
        let zip = temp.zip("two.zip", &[("a/x.lua", b"1"), ("b/x.lua", b"2")]);
        assert!(!install(&temp.root(), &[zip], true).ok());
        assert!(!temp.root().join("scripts").exists());
    }

    #[test]
    fn limits_hold() {
        let temp = Temp::new("limits");
        let zip = temp.zip("l.zip", &[("a.ini", b"12345"), ("b.ini", b"12345")]);
        for limits in [
            Limits { files: 1, ..LIMITS },
            Limits { total: 9, ..LIMITS },
            Limits { file: 4, ..LIMITS },
        ] {
            let report = install_within(&temp.root(), std::slice::from_ref(&zip), true, limits);
            assert!(!report.ok() && !report.applied);
        }
        assert!(temp.files().is_empty());
    }

    #[test]
    fn remove_keeps_the_bytes_and_takes_the_mirror() {
        let temp = Temp::new("remove");
        temp.write("root/mods/a.dll", b"same");
        temp.write("root/native/mods/a.dll", b"same");
        temp.write("root/plugins/disabled/b.asi", b"one");
        temp.write("root/native/plugins/disabled/b.asi", b"other");
        let removal = remove(&temp.root(), "mods\\a.dll");
        assert!(removal.ok(), "{:?}", removal.error);
        assert_eq!(removal.removed, "mods/a.dll");
        assert!(removal.backup.starts_with("mods/removed/") && removal.backup.ends_with("-a.dll"));
        assert_eq!(
            fs::read(temp.root().join(&removal.backup)).unwrap(),
            b"same"
        );
        assert!(!temp.root().join("mods/a.dll").exists());
        assert!(!temp.root().join("native/mods/a.dll").exists());

        let removal = remove(&temp.root(), "plugins/disabled/b.asi");
        assert!(
            removal.backup.starts_with("plugins/removed/"),
            "{:?}",
            removal.error
        );
        assert!(temp.root().join("native/plugins/disabled/b.asi").exists());
    }

    #[test]
    fn remove_refuses_other_files() {
        let temp = Temp::new("refuse");
        for file in [
            "root/tequila.exe",
            "root/winmm.dll",
            "root/mods/tequila_native.dll",
            "root/mods/notes.md",
            "root/mods/removed/1-a.dll",
        ] {
            temp.write(file, b"x");
        }
        let before = temp.files();
        for path in [
            "tequila.exe",
            "winmm.dll",
            "mods/tequila_native.dll",
            "mods/notes.md",
            "mods/removed/1-a.dll",
            "mods/../tequila.exe",
            "/mods/a.dll",
            "mods/missing.dll",
        ] {
            assert!(!remove(&temp.root(), path).ok(), "{path}");
        }
        assert_eq!(temp.files(), before);
    }

    #[test]
    fn a_running_bisect_stops_both() {
        let temp = Temp::new("bisect");
        temp.write("root/ModLibrary/bisect.json", br#"{"active": true}"#);
        temp.write("root/mods/a.dll", b"x");
        let script = temp.write("in/menu.luau", b"new");
        let report = install(&temp.root(), &[script], true);
        assert!(!report.ok() && !report.applied);
        assert!(!remove(&temp.root(), "mods/a.dll").ok());
        assert_eq!(temp.files(), ["ModLibrary/bisect.json", "mods/a.dll"]);
    }

    #[test]
    fn a_pending_change_stops_both() {
        let temp = Temp::new("pending");
        temp.write("root/ModLibrary/pending.json", b"{}");
        temp.write("root/mods/a.dll", b"x");
        let script = temp.write("in/menu.luau", b"new");
        let error = install(&temp.root(), &[script], true).error.unwrap();
        assert!(error.contains("pending"), "{error}");
        let error = remove(&temp.root(), "mods/a.dll").error.unwrap();
        assert!(error.contains("pending"), "{error}");
        assert_eq!(temp.files(), ["ModLibrary/pending.json", "mods/a.dll"]);
    }

    #[test]
    fn an_unsupported_zip_method_is_blocked_in_a_preview() {
        let temp = Temp::new("method");
        let path = temp.zip("m.zip", &[("a.ini", b"x")]);
        let mut data = fs::read(&path).unwrap();
        // The method field of the local and of the central header.
        for (signature, offset) in [(b"PK\x03\x04", 8), (b"PK\x01\x02", 10)] {
            let at = data.windows(4).position(|w| w == signature).unwrap();
            data[at + offset..at + offset + 2].copy_from_slice(&12u16.to_le_bytes());
        }
        fs::write(&path, data).unwrap();
        let report = install(&temp.root(), &[path], false);
        assert!(!report.ok());
        assert!(report.blockers[0].contains("not supported"), "{report:?}");
    }

    #[test]
    fn a_file_and_a_folder_of_one_name_are_blocked() {
        let temp = Temp::new("clash");
        for files in [
            ["mods/a.ini", "mods/a.ini/b.ini"],
            ["mods/x.ini/b.ini", "mods/X.ini"],
        ] {
            let zip = temp.zip("c.zip", &[(files[0], b"1"), (files[1], b"2")]);
            let report = install(&temp.root(), &[zip], true);
            assert!(!report.ok() && !report.applied, "{files:?}");
            assert_eq!(report.blockers.len(), 1, "{report:?}");
        }
        assert!(temp.files().is_empty());
    }

    #[test]
    fn an_explicit_native_path_is_kept() {
        let temp = Temp::new("explicit");
        fs::create_dir_all(temp.root().join("native")).unwrap();
        let zip = temp.zip(
            "n.zip",
            &[
                ("native/scripts/a.lua", b"native"),
                ("scripts/a.lua", b"root"),
                ("native/scripts/only.lua", b"only"),
            ],
        );
        let report = install(&temp.root(), &[zip], true);
        assert!(report.applied, "{report:?}");
        assert_eq!(
            temp.files(),
            [
                "native/scripts/a.lua",
                "native/scripts/only.lua",
                "scripts/a.lua"
            ]
        );
        assert_eq!(
            fs::read(temp.root().join("native/scripts/a.lua")).unwrap(),
            b"native"
        );
    }

    #[test]
    fn the_mod_host_of_tequila_is_protected() {
        let temp = Temp::new("modhost");
        for name in ["mods/tequila-modhost.dll", "Tequila_ModHost.dll"] {
            let zip = temp.zip("h.zip", &[(name, b"x")]);
            assert!(!install(&temp.root(), &[zip], true).ok(), "{name}");
            temp.write(&format!("root/{name}"), b"x");
            assert!(!remove(&temp.root(), name).ok(), "{name}");
        }
    }

    #[test]
    fn device_names_and_disguised_names_are_refused() {
        let long = "a".repeat(256);
        for name in [
            "conin$",
            "CONOUT$.txt",
            "com\u{b9}.ini",
            "LPT\u{b3}",
            "com1 .txt",
            "a\u{202e}ini.dll",
            "a\u{2066}b",
            long.as_str(),
        ] {
            assert!(bad_name(name).is_some(), "{name:?}");
        }
        assert!(bad_name("common.ini").is_none());
    }

    #[test]
    fn a_differing_or_switched_off_twin_is_seen() {
        let temp = Temp::new("twins");
        temp.write("root/mods/a.dll", b"same");
        temp.write("root/native/mods/disabled/a.dll", b"same");
        temp.write("root/native/mods/a.dll", b"other");
        let removal = remove(&temp.root(), "mods/a.dll");
        assert!(removal.ok(), "{removal:?}");
        assert!(removal.twin_backup.starts_with("native/mods/removed/"));
        assert!(removal.warnings[0].starts_with("native/mods/a.dll differs"));
        assert!(temp.root().join("native/mods/a.dll").exists());
        assert!(!temp.root().join("native/mods/disabled/a.dll").exists());
        assert!(removal.to_json().get("twin_backup").is_some());

        temp.write("root/plugins/disabled/b.asi", b"one");
        temp.write("root/native/plugins/b.asi", b"one");
        let removal = remove(&temp.root(), "plugins/disabled/b.asi");
        assert!(removal.ok(), "{removal:?}");
        assert!(!temp.root().join("native/plugins/b.asi").exists());
    }

    /// Keeps others from renaming or deleting the file while the handle lives.
    #[cfg(windows)]
    fn pin(path: &Path) -> File {
        use std::os::windows::fs::OpenOptionsExt as _;
        File::options().read(true).share_mode(1).open(path).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_install_or_removal_is_rolled_back() {
        let temp = Temp::new("rollback");
        temp.write("root/scripts/a.lua", b"old a");
        temp.write("root/scripts/c.lua", b"old c");
        let zip = temp.zip(
            "r.zip",
            &[
                ("scripts/a.lua", b"new a"),
                ("scripts/b.lua", b"new b"),
                ("scripts/c.lua", b"new c"),
            ],
        );
        let held = pin(&temp.root().join("scripts/c.lua"));
        let report = install(&temp.root(), &[zip], true);
        assert!(!report.applied && report.error.is_some(), "{report:?}");
        assert_eq!(temp.files(), ["scripts/a.lua", "scripts/c.lua"]);
        assert_eq!(
            fs::read(temp.root().join("scripts/a.lua")).unwrap(),
            b"old a"
        );
        drop(held);

        temp.write("root/native/scripts/a.lua", b"old a");
        let held = pin(&temp.root().join("native/scripts/a.lua"));
        assert!(!remove(&temp.root(), "scripts/a.lua").ok());
        assert_eq!(
            temp.files(),
            ["native/scripts/a.lua", "scripts/a.lua", "scripts/c.lua"]
        );
        drop(held);
    }
}
