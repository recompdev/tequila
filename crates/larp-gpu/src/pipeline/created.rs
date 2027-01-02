//! Every pipeline the title creates, kept on disk as the title described
//! it with the containers of its shaders, so that the next start can make
//! the host pipeline of each before the title creates it (`make::listed`).
//!
//! The title creates its whole set while it loads, the same in every run:
//! some 60,000 in its first seconds, before its menu (54,474 vertex and
//! pixel pipelines, its 2,682 compute, 2,829 with a mesh stage), and some
//! 23,500 after the start is pressed, about 23 s before its world's first
//! frame (21,984 of them with a mesh stage: the world's materials); tens
//! more in minutes of play. It never says which of
//! them a place in the world draws with: its own are precompiled, so it
//! creates every permutation and binds what it needs. Compiled anew the
//! second batch takes minutes (3.5 of them on 32 threads) and
//! the title gives it 23 seconds; with this list they are compiled while
//! the menu shows.
//!
//! A record is one creation: its shaders by stage and container hash, then
//! the subobjects of its stream that the graphics state reads
//! (`GraphicsState::read`), as the title passed them, with an input
//! layout's elements and names written out in place of its pointers. A
//! record replayed goes through the same reading as the title's call, so
//! the list outlives a change to how those subobjects are read, and a
//! change to the translator. A subobject type the reading newly takes is
//! not in the records written before: the runs after such a change list
//! those creations again, and the files are then to be deleted for a run
//! to write anew.
//!
//! Three files beside the pipelines' blobs. [`FILE`]: [`TAG`], then each record
//! behind its length. [`SHADERS_FILE`]: the containers the records name.
//! [`QUADS_FILE`]: the keys of the pipelines a draw asked a quad mask
//! variant of, which the title says only at the draw ([`note_drawn`]). A
//! run appends what the files lack; creations are told apart by the key a
//! title pipeline has across runs (`make::key_of`: the title's bytes can
//! differ in their padding). The creating thread only puts its record
//! aside ([`note`]); the files are read and written by whoever saves
//! ([`save`]: the blobs' writer, and the end). The first save indexes the
//! files a record at a time, keeping only their keys. A file's
//! reading ends at the first record that does not read (one a kill cut
//! short), and the next append writes over it.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, Weak};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::PCSTR;

use super::Shader;
use super::host::GraphicsState;

const FILE: &str = "created-pipelines.bin";
const TAG: &[u8; 8] = b"VICPSOS1";
/// The containers of the listed creations' shaders, each behind its length.
const SHADERS_FILE: &str = "created-shaders.bin";
const SHADERS_TAG: &[u8; 8] = b"VICPSHD1";
/// The keys of the pipelines a draw asked a quad mask variant of, a line each.
const QUADS_FILE: &str = "quad-pipelines.txt";
/// The keys of the pipelines actually drawn in earlier runs, a line each, so
/// the next launch preloads them into RAM during startup (`make::listed`).
const DRAWN_FILE: &str = "drawn-pipelines.txt";
/// Wave 5L: the run each drawn pipeline was last drawn in, a line each
/// (`<key> <run>`, [`RunLine`]), appended once per key and run by [`save`].
/// [`DRAWN_FILE`] only ever grows: every pipeline any run drew (cutscenes,
/// interiors, the wardrobe of a month ago) was preloaded at every start and
/// its host pipeline held for the whole run, the driver's code of each in
/// the card's memory in no pool. On a card of at most [`DRAWN_TRIM_CARD`]
/// [`drawn`] keeps those drawn in the last [`DRAWN_KEEP_RUNS`] runs; the rest
/// are made and let go at the start as any listed pipeline, and made again
/// from their blob on disk at their first draw.
const DRAWN_RUNS_FILE: &str = "drawn-runs.txt";
/// Runs a drawn pipeline stays in a tight card's startup preload after the
/// last run that drew it (`LARP_DRAWN_KEEP_RUNS`: a count, or `0` for all).
const DRAWN_KEEP_RUNS: u32 = 8;
/// Cards whose budget is at most this trim the drawn preload ([`drawn`]).
const DRAWN_TRIM_CARD: u64 = 12 << 30;
/// Entries of [`DRAWN_RUNS_FILE`] older than this many runs are left out
/// when it is rewritten ([`runs_and_this_run`]): they are trimmed either way.
const DRAWN_RUNS_FORGET: u32 = 64;
/// Opt-in import bounds for external `drawn-pipelines.txt` files
/// (`LARP_DRAWN_IMPORT`). Caps both byte volume and line count so malformed or
/// oversized files cannot exhaust memory or stall startup.
const DRAWN_IMPORT_MAX_BYTES: u64 = 16 * 1024 * 1024;
const DRAWN_IMPORT_MAX_LINES: usize = 250_000;
const DRAWN_IMPORT_MAX_LINE_BYTES: usize = 128;
const DRAWN_IMPORT_WARN_LIMIT: usize = 3;

/// The stages a record names, by their number in it.
const STAGES: [&str; 8] = ["vertex", "pixel", "domain", "hull", "geometry", "compute", "amplification", "mesh"];

/// The input layout's subobject type: the one whose data is pointers.
const INPUT_LAYOUT: u32 = 12;

/// One creation, taken down while the title's description is read.
pub(crate) struct Record {
    /// Per shader: its stage's number, then its container hash.
    shaders: smallvec::SmallVec<[u8; 32]>,
    count: u8,
    /// The subobjects of a stream, each as its type, its length and its
    /// data; `None` for a description that is no stream.
    state: Option<Vec<u8>>,
}

impl Record {
    pub(crate) fn new(stream: bool) -> Record {
        Record { shaders: smallvec::SmallVec::new(), count: 0, state: stream.then(Vec::new) }
    }

    pub(crate) fn shader(&mut self, s: &Shader) {
        let (Some(stage), Ok(hash)) = (STAGES.iter().position(|&n| n == s.stage), u64::from_str_radix(&s.hash, 16))
        else {
            return;
        };
        self.shaders.push(stage as u8);
        self.shaders.extend_from_slice(&hash.to_le_bytes());
        self.count += 1;
    }

    /// The stream's subobjects as taken down: all the graphics state was
    /// read from. `None` for a description that is no stream.
    pub(super) fn state(&self) -> Option<&[u8]> {
        self.state.as_deref()
    }

    /// Takes down a subobject the graphics state read.
    ///
    /// # Safety
    /// `at` points at a whole subobject of type `kind`, `size` bytes long.
    pub(crate) unsafe fn subobject(&mut self, kind: u32, at: *const u8, size: usize) {
        let Some(state) = &mut self.state else { return };
        let start = state.len();
        state.extend_from_slice(&kind.to_le_bytes());
        // Write directly into the stream and fill in the variable payload
        // length afterwards. Offsets stay valid across reallocations.
        state.extend_from_slice(&0u32.to_le_bytes());
        if kind == INPUT_LAYOUT {
            // SAFETY: an input layout's description lies at +8; its
            // elements and their names are the title's, alive for the call.
            unsafe {
                let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                if layout.pInputElementDescs.is_null() {
                    state.truncate(start);
                    return;
                }
                let elements = std::slice::from_raw_parts(layout.pInputElementDescs, layout.NumElements as usize);
                state.extend_from_slice(&layout.NumElements.to_le_bytes());
                for e in elements {
                    let name = CStr::from_ptr(e.SemanticName.0.cast()).to_bytes();
                    state.extend_from_slice(&(name.len() as u32).to_le_bytes());
                    state.extend_from_slice(name);
                    for field in [
                        e.SemanticIndex,
                        e.Format.0 as u32,
                        e.InputSlot,
                        e.AlignedByteOffset,
                        e.InputSlotClass.0 as u32,
                        e.InstanceDataStepRate,
                    ] {
                        state.extend_from_slice(&field.to_le_bytes());
                    }
                }
            }
        } else {
            // SAFETY: the caller's subobject; its data begins at +4.
            state.extend_from_slice(unsafe { std::slice::from_raw_parts(at.add(4), size.saturating_sub(4)) });
        }
        let len = (state.len() - start - 8) as u32;
        state[start + 4..start + 8].copy_from_slice(&len.to_le_bytes());
    }

    fn body(&self) -> Vec<u8> {
        let state = self.state.as_deref().unwrap_or_default();
        let mut body = Vec::with_capacity(2 + self.shaders.len() + state.len());
        body.push(self.count);
        body.extend_from_slice(&self.shaders);
        body.push(u8::from(self.state.is_some()));
        body.extend_from_slice(state);
        body
    }
}

/// A pipeline key (`make::key_of`, `make::quad_key`: 32 lowercase hex digits)
/// as its 16 bytes. The sets below hold one per creation the title makes
/// (~94k) for the whole run, twice over (this run's and the files'): as a
/// `String` each was 24 bytes inline plus a 32-byte heap block and its
/// allocator overhead, as bytes it is 16 inline.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct Key([u8; 16]);

/// A shader container's hash as logged (`Shader::hash`: the first 16 hex
/// digits of its BLAKE3) as its 8 bytes.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct ShaderKey([u8; 8]);

/// `N` bytes from their `2 * N` lowercase hex digits; anything else (never a
/// key `make` gives) by the BLAKE3 of its text, so equal text still meets.
fn packed<const N: usize>(text: &str) -> [u8; N] {
    let mut out = [0u8; N];
    let hex = text.as_bytes();
    let nibble = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    if hex.len() == 2 * N
        && out.iter_mut().zip(hex.chunks_exact(2)).all(|(o, pair)| match (nibble(pair[0]), nibble(pair[1])) {
            (Some(hi), Some(lo)) => {
                *o = hi << 4 | lo;
                true
            }
            _ => false,
        })
    {
        return out;
    }
    out.copy_from_slice(&blake3::hash(hex).as_bytes()[..N]);
    out
}

impl Key {
    fn of(key: &str) -> Key {
        Key(packed(key))
    }
}

impl ShaderKey {
    fn of(hash: &str) -> ShaderKey {
        ShaderKey(packed(hash))
    }
    /// A container's, as `Shader::hash` names it.
    fn of_container(container: &[u8]) -> ShaderKey {
        let mut out = [0u8; 8];
        out.copy_from_slice(&blake3::hash(container).as_bytes()[..8]);
        ShaderKey(out)
    }
}

/// The 32 hex digits the key files hold, a line each.
impl std::fmt::Display for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// This run's creations: their keys and their shaders' hashes, and what
/// of them is not looked up in the files yet (records by key, containers
/// by hash).
#[derive(Default)]
struct Noted {
    keys: crate::host::FastSet<Key>,
    fresh: Vec<(Key, Vec<u8>)>,
    shaders: crate::host::FastSet<ShaderKey>,
    // The shared shader already owns its immutable container until the end of the run.
    fresh_shaders: Vec<Arc<Shader>>,
}

// Only the checkpoint side deduplicates history. Each Pending sends at
// most once (the winning first request), even across recording workers.
type DrawHint = (Key, Option<Key>);

struct History {
    tx: std::sync::mpsc::Sender<DrawHint>,
    inbox: Mutex<Inbox>,
}

struct Inbox {
    rx: std::sync::mpsc::Receiver<DrawHint>,
    hints: Hints,
}

impl History {
    fn new() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self { tx, inbox: Mutex::new(Inbox { rx, hints: Hints::default() }) }
    }

    fn collect(&self) -> std::sync::MutexGuard<'_, Inbox> {
        let mut guard = self.inbox.lock().unwrap_or_else(|e| e.into_inner());
        let Inbox { rx, hints } = &mut *guard;
        for (key, base) in rx.try_iter() {
            hints.record(key, base);
        }
        guard
    }
}

#[derive(Default)]
struct Hints {
    quads: crate::host::FastSet<Key>,
    fresh_quads: Vec<Key>,
    drawn: crate::host::FastSet<Key>,
    fresh_drawn: Vec<Key>,
}

static NOTED: std::sync::LazyLock<Mutex<Noted>> = std::sync::LazyLock::new(Mutex::default);
static HISTORY: std::sync::LazyLock<History> = std::sync::LazyLock::new(History::new);

/// The title created the pipeline with `key`, described by `record`, of
/// `shaders`: put aside for the next save, with the containers of its
/// shaders, if this run has not seen the key. Nothing is kept without a
/// cache folder.
pub(crate) fn note(key: &str, record: &Record, shaders: &[Arc<Shader>]) {
    if super::blobs::dir().is_none() {
        return;
    }
    let key = Key::of(key);
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    if noted.keys.insert(key) {
        noted.fresh.push((key, record.body()));
        for s in shaders {
            if noted.shaders.insert(ShaderKey::of(&s.hash)) {
                noted.fresh_shaders.push(Arc::clone(s));
            }
        }
    }
}

impl Hints {
    fn record(&mut self, key: Key, quad_base: Option<Key>) {
        if self.drawn.insert(key) {
            self.fresh_drawn.push(key);
        }
        if let Some(base) = quad_base && self.quads.insert(base) {
            self.fresh_quads.push(base);
        }
    }
}

/// Publish both preload hints for a variant in one message. The drawn
/// file uses the variant key, the quad file its base pipeline's key.
pub(super) fn note_drawn(key: &str, quad_base: Option<&str>) {
    if super::blobs::dir().is_none() {
        return;
    }
    let key = Key::of(key);
    let base = quad_base.map(Key::of);
    // The static receiver lives for the process. No checkpoint lock on a bind.
    let _ = HISTORY.tx.send((key, base));
}

#[test]
fn draws_during_checkpoint_are_collected_once_at_the_next_snapshot() {
    let history = History::new();
    let (base, variant) = (Key([1; 16]), Key([2; 16]));
    history.tx.send((base, None)).unwrap();
    let mut snapshot = history.collect();
    assert_eq!(std::mem::take(&mut snapshot.hints.fresh_drawn), [base]);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| history.tx.send((variant, Some(base))).unwrap());
        }
    });
    assert!(snapshot.hints.fresh_quads.is_empty());
    drop(snapshot);
    let next = history.collect();
    assert_eq!(next.hints.fresh_drawn, [variant]);
    assert_eq!(next.hints.fresh_quads, [base]);
}

#[test]
fn quad_hint_is_independent_of_prior_draw_history() {
    let mut hints = Hints::default();
    let (base, variant) = (Key([1; 16]), Key([2; 16]));
    hints.record(base, None);
    hints.record(variant, None);
    hints.record(variant, Some(base));
    hints.record(variant, Some(base));
    assert_eq!(hints.fresh_drawn, [base, variant]);
    assert_eq!(hints.fresh_quads, [base]);
}

/// Whether anything waits for a save.
pub(crate) fn waiting() -> bool {
    {
        let n = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        if !n.fresh.is_empty() || !n.fresh_shaders.is_empty() {
            return true;
        }
    }
    let h = &HISTORY.collect().hints;
    !h.fresh_quads.is_empty() || !h.fresh_drawn.is_empty()
}

/// The files as the saves of this run know them: the keys of the list's
/// records, the hashes of the stored containers, each file's length up to
/// its last whole record, and the pipelines with a quad mask variant.
struct Disk {
    keys: HashSet<Key>,
    whole: u64,
    shaders: HashSet<ShaderKey>,
    shaders_whole: u64,
    quads: HashSet<Key>,
    drawn: HashSet<Key>,
}

static DISK: Mutex<Option<Disk>> = Mutex::new(None);

const IO_BUFFER: usize = 1024 * 1024;

/// A missing file has no entries. Propagate other errors so a subsequent
/// save retries the scan before truncating either file.
fn index_file<K: Eq + std::hash::Hash>(
    path: &Path,
    tag: &[u8; 8],
    key: fn(&[u8]) -> Option<K>,
) -> io::Result<(HashSet<K>, u64)> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((HashSet::new(), 0)),
        Err(e) => return Err(e),
    };
    index_records(BufReader::with_capacity(IO_BUFFER, file), tag, key)
}

/// The save index leaves the record buffer in place for the next read.
fn index_records<K: Eq + std::hash::Hash>(
    input: impl Read,
    tag: &[u8; 8],
    key: fn(&[u8]) -> Option<K>,
) -> io::Result<(HashSet<K>, u64)> {
    let mut keys = HashSet::new();
    let whole = read_records(input, tag, |body| {
        let Some(key) = key(body) else { return false };
        keys.insert(key);
        true
    })?;
    Ok((keys, whole))
}

/// Only a short read ending in Ok(0) is a torn tail. Propagate actual
/// errors (even UnexpectedEof) so a failed save scan cannot truncate the file.
fn read_field(input: &mut impl Read, mut field: &mut [u8]) -> io::Result<bool> {
    while !field.is_empty() {
        match input.read(field) {
            Ok(0) => return Ok(false),
            Ok(n) => field = &mut field[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

/// Stop before the first incomplete or rejected record. Both indexes need
/// only one copy of consecutive empty records, but every length counts.
fn read_records(
    mut input: impl Read,
    tag: &[u8; 8],
    mut accept: impl FnMut(&mut Vec<u8>) -> bool,
) -> io::Result<u64> {
    let mut header = [0; 8];
    if !read_field(&mut input, &mut header)? || &header != tag {
        return Ok(0);
    }
    let mut whole = tag.len() as u64;
    let mut body = Vec::new();
    let mut previous_empty = false;
    let mut len = [0; 4];
    while read_field(&mut input, &mut len)? {
        let len = u32::from_le_bytes(len) as usize;
        if len == 0 && previous_empty {
            whole += 4;
            continue;
        }
        previous_empty = len == 0;
        body.clear();
        // A torn length can claim up to 4 GiB. Grow large records only as
        // bytes arrive, reserving a complete buffer only for small records.
        if body.capacity() == 0 && len <= IO_BUFFER {
            body.try_reserve_exact(len).map_err(io::Error::other)?;
        }
        if input.by_ref().take(len as u64).read_to_end(&mut body)? != len || !accept(&mut body) {
            break;
        }
        whole += 4 + len as u64;
    }
    Ok(whole)
}

fn load_disk(dir: &Path) -> io::Result<Disk> {
    let (keys, whole) = index_file(&dir.join(FILE), TAG, |body| indexed_key(body).map(|key| Key::of(&key)))?;
    let (shaders, shaders_whole) =
        index_file(&dir.join(SHADERS_FILE), SHADERS_TAG, |body| Some(ShaderKey::of_container(body)))?;
    Ok(Disk {
        keys,
        whole,
        shaders,
        shaders_whole,
        quads: read_packed_keys(&dir.join(QUADS_FILE)),
        drawn: read_packed_keys(&dir.join(DRAWN_FILE)),
    })
}

/// Writes `bodies`, each behind its length, at `whole` of the file at
/// `path` (behind `tag` in a new file); the file's length then.
fn append<'a>(path: &Path, whole: u64, tag: &[u8; 8], bodies: impl Iterator<Item = &'a [u8]>) -> std::io::Result<u64> {
    let mut file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::End(0))?;
    let mut out = BufWriter::with_capacity(IO_BUFFER, file);
    if whole == 0 {
        out.write_all(tag)?;
    }
    for body in bodies {
        let len = u32::try_from(body.len()).map_err(|_| std::io::ErrorKind::InvalidInput)?;
        out.write_all(&len.to_le_bytes())?;
        out.write_all(body)?;
    }
    out.flush()?;
    out.get_ref().sync_data()?;
    out.stream_position()
}

/// Keep the text lists streaming too. Repeated lines after a failed
/// append are harmless because the reader collects them into a set.
fn append_keys(path: &Path, keys: &[impl std::fmt::Display]) -> io::Result<()> {
    let mut file = std::fs::OpenOptions::new().create(true).read(true).append(true).open(path)?;
    // A kill can cut the last line short. End it so the next key stands
    // alone, preserving even a complete key missing only its newline.
    let torn = file.seek(SeekFrom::End(0))? > 0 && {
        file.seek(SeekFrom::End(-1))?;
        let mut last = [0];
        file.read_exact(&mut last)?;
        last != [b'\n']
    };
    let mut out = BufWriter::new(file);
    if torn {
        out.write_all(b"\n")?;
    }
    for key in keys {
        writeln!(out, "{key}")?;
    }
    out.flush()
}

fn read_keys(path: &Path) -> HashSet<String> {
    let Ok(file) = std::fs::File::open(path) else { return HashSet::new() };
    read_key_lines(BufReader::new(file))
}

/// [`read_keys`] for the save's index, as bytes ([`Key`]).
fn read_packed_keys(path: &Path) -> HashSet<Key> {
    let Ok(file) = std::fs::File::open(path) else { return HashSet::new() };
    read_key_lines_as(BufReader::new(file), Key::of)
}

fn read_key_lines(reader: impl BufRead) -> HashSet<String> {
    read_key_lines_as(reader, str::to_owned)
}

// Adapted from hodenbaer #1521 (dd6bfd84), following HailLucifer666 #1090.
fn read_key_lines_as<K: Eq + std::hash::Hash>(mut reader: impl BufRead, of: impl Fn(&str) -> K) -> HashSet<K> {
    // Both files contain the 32 lowercase hex digits of key_of or quad_key.
    // A corrupt line must neither end the scan at an invalid UTF-8 byte nor
    // grow the line buffer indefinitely. Accept LF, CRLF and a whole final
    // key without a terminator. Stop on a real read error.
    // Use one read bound. Only the prefix check below decides where a
    // text editor's UTF-8 signature is allowed.
    const BOM: &[u8] = b"\xef\xbb\xbf";
    const MAX_LINE: usize = BOM.len() + 32 + 2 + 1; // BOM, key, CRLF, overflow byte
    let mut first = true;
    let mut keys = HashSet::new();
    let mut buf = Vec::with_capacity(MAX_LINE);
    loop {
        buf.clear();
        let at_start = std::mem::take(&mut first);
        match (&mut reader).take(MAX_LINE as u64).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(MAX_LINE) => {
                if !buf.ends_with(b"\n") && reader.skip_until(b'\n').is_err() {
                    break;
                }
                continue;
            }
            Ok(_) => {}
        }
        let buf = if at_start { buf.strip_prefix(BOM).unwrap_or(&buf) } else { &buf };
        let line = buf.strip_suffix(b"\r\n").or_else(|| buf.strip_suffix(b"\n")).unwrap_or(buf);
        if line.len() == 32 && line.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            keys.insert(of(std::str::from_utf8(line).expect("ASCII hex")));
        }
    }
    keys
}

/// Appends what was put aside and the files lack: the containers first,
/// so that the list names no shader the store has not. How many creations
/// it wrote and how many the list holds then; `None` with no cache folder
/// or nothing put aside. What a failed write leaves unwritten is put aside
/// again.
pub(crate) fn save() -> Option<std::io::Result<(usize, usize)>> {
    let dir = super::blobs::dir()?;
    // Held over the writes: one save at a time.
    let mut disk = DISK.lock().unwrap_or_else(|e| e.into_inner());
    let disk = match disk.as_mut() {
        Some(disk) => disk,
        None if !waiting() => return None,
        // A metadata checkpoint can beat the first blob writer, and some
        // drivers never return a blob. The history needs its own directory.
        None => match std::fs::create_dir_all(dir).and_then(|()| load_disk(dir)) {
            Ok(index) => disk.insert(index),
            Err(e) => return Some(Err(e)),
        },
    };
    // Collect draws before taking the creation snapshot. A later draw
    // stays queued for the next checkpoint, even during file writes.
    let (fresh, fresh_shaders, fresh_quads, fresh_drawn) = {
        let hints = &mut HISTORY.collect().hints;
        let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        (
            std::mem::take(&mut noted.fresh),
            std::mem::take(&mut noted.fresh_shaders),
            std::mem::take(&mut hints.fresh_quads),
            std::mem::take(&mut hints.fresh_drawn),
        )
    };
    if fresh.is_empty() && fresh_shaders.is_empty() && fresh_quads.is_empty() && fresh_drawn.is_empty() {
        return None;
    }
    // Every key this run drew, whether the list has it or not ([`DRAWN_RUNS_FILE`]).
    // Best effort: a key whose run is not written only ages out of a tight
    // card's preload sooner, to be made from its blob at its next draw.
    if !fresh_drawn.is_empty() {
        let run = this_run(dir);
        let lines: Vec<_> = fresh_drawn.iter().map(|&key| RunLine(key, run)).collect();
        if let Err(e) = append_keys(&dir.join(DRAWN_RUNS_FILE), &lines) {
            tracing::debug!(error = %e, "pipelines: the runs of the drawn pipelines could not be written");
        }
    }
    let new_shaders: Vec<_> =
        fresh_shaders.into_iter().filter(|s| !disk.shaders.contains(&ShaderKey::of(&s.hash))).collect();
    let new: Vec<_> = fresh.into_iter().filter(|(key, _)| !disk.keys.contains(key)).collect();
    let new_quads: Vec<_> = fresh_quads.into_iter().filter(|key| !disk.quads.contains(key)).collect();
    let new_drawn: Vec<_> = fresh_drawn.into_iter().filter(|key| !disk.drawn.contains(key)).collect();
    let put_back = |new_shaders, new, new_quads: Vec<Key>, new_drawn: Vec<Key>| {
        {
            let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
            noted.fresh_shaders.extend::<Vec<_>>(new_shaders);
            noted.fresh.extend::<Vec<_>>(new);
        }
        let hints = &mut HISTORY.inbox.lock().unwrap_or_else(|e| e.into_inner()).hints;
        hints.fresh_quads.extend(new_quads);
        hints.fresh_drawn.extend(new_drawn);
    };
    if !new_shaders.is_empty() {
        let bodies = new_shaders.iter().map(|s| s.container.as_slice());
        match append(&dir.join(SHADERS_FILE), disk.shaders_whole, SHADERS_TAG, bodies) {
            Ok(whole) => {
                disk.shaders_whole = whole;
                disk.shaders.extend(new_shaders.iter().map(|s| ShaderKey::of(&s.hash)));
            }
            Err(e) => {
                put_back(new_shaders, new, new_quads, new_drawn);
                return Some(Err(e));
            }
        }
    }
    if !new.is_empty() {
        match append(&dir.join(FILE), disk.whole, TAG, new.iter().map(|(_, body)| body.as_slice())) {
            Ok(whole) => disk.whole = whole,
            Err(e) => {
                put_back(Vec::new(), new, new_quads, new_drawn);
                return Some(Err(e));
            }
        }
    }
    let count = new.len();
    disk.keys.extend(new.into_iter().map(|(key, _)| key));
    if !new_quads.is_empty() {
        match append_keys(&dir.join(QUADS_FILE), &new_quads) {
            Ok(()) => disk.quads.extend(new_quads),
            Err(e) => {
                put_back(Vec::new(), Vec::new(), new_quads, new_drawn);
                return Some(Err(e));
            }
        }
    }
    if !new_drawn.is_empty() {
        match append_keys(&dir.join(DRAWN_FILE), &new_drawn) {
            Ok(()) => disk.drawn.extend(new_drawn),
            Err(e) => {
                put_back(Vec::new(), Vec::new(), Vec::new(), new_drawn);
                return Some(Err(e));
            }
        }
    }
    Some(Ok((count, disk.keys.len())))
}

// Bound both the payload and the number of records awaiting hashing.
// Duplicate containers can be released between batches, even in a long file.
const BATCH_BYTES: usize = 16 * IO_BUFFER;
const BATCH_RECORDS: usize = 4096;

fn parse_shaders(
    input: impl Read,
    needed: Option<&HashSet<&str>>,
) -> io::Result<(HashMap<String, StoredShader>, u64)> {
    let mut stored = HashMap::new();
    let mut batch = Vec::new();
    let mut bytes = 0;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
    let whole = read_records(input, SHADERS_TAG, |body| {
        // Do not pin spare capacity from incremental growth in a shared shader.
        body.shrink_to_fit();
        bytes += body.len();
        batch.push(std::mem::take(body));
        if batch.len() == BATCH_RECORDS || bytes >= BATCH_BYTES {
            index_shader_batch(&mut stored, &mut batch, bytes, threads, needed);
            bytes = 0;
        }
        true
    })?;
    index_shader_batch(&mut stored, &mut batch, bytes, threads, needed);
    Ok((stored, whole))
}

/// Hash large batches in parallel, then insert in file order. A repeated
/// short key must always select the last complete record, even across batches.
fn index_shader_batch(
    stored: &mut HashMap<String, StoredShader>,
    batch: &mut Vec<Vec<u8>>,
    bytes: usize,
    max_threads: usize,
    needed: Option<&HashSet<&str>>,
) {
    let mut insert = |hash: blake3::Hash, container| {
        let hex = hash.to_hex();
        let key = &hex[..16];
        if needed.is_none_or(|keys| keys.contains(key)) {
            stored.insert(key.to_owned(), StoredShader::Bytes(hash, container));
        }
    };
    let threads = max_threads.min(batch.len() / 64);
    if threads <= 1 || bytes < 256 * 1024 {
        for container in batch.drain(..) {
            insert(blake3::hash(&container), container);
        }
        return;
    }

    let chunk_size = (batch.len() / (threads * 4)).clamp(16, 256);
    let mut hashes: Vec<Vec<blake3::Hash>> = vec![Vec::new(); batch.len().div_ceil(chunk_size)];
    let work = Mutex::new(batch.chunks(chunk_size).zip(&mut hashes));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let Some((chunk, output)) = work.lock().unwrap_or_else(|e| e.into_inner()).next() else {
                    break;
                };
                output.extend(chunk.iter().map(|container| blake3::hash(container)));
            });
        }
    });
    for (container, hash) in batch.drain(..).zip(hashes.into_iter().flatten()) {
        insert(hash, container);
    }
}

/// A listed shader may be used by thousands of pipelines. The listing thread
/// hands over its bytes once and caches the shared shader for this replay.
/// The short key identifies a record in this file. The shared table still
/// compares full content hashes with shaders supplied by the title.
pub(crate) enum StoredShader {
    Bytes(blake3::Hash, Vec<u8>),
    Shared(Arc<Shader>),
}

impl StoredShader {
    pub(crate) fn resolve(&mut self, stage: &'static str) -> Arc<Shader> {
        match self {
            Self::Shared(shader) => Arc::clone(shader),
            Self::Bytes(hash, bytes) => {
                let shader = super::shared_shader(stage, *hash, Cow::Owned(std::mem::take(bytes)));
                *self = Self::Shared(Arc::clone(&shader));
                shader
            }
        }
    }
}

/// The container of every shader a listed creation names, by its hash as
/// logged; empty with no cache folder or no file.
pub(crate) fn containers() -> HashMap<String, StoredShader> {
    load_containers(None)
}

/// Keep only requested containers between batches. Later records can
/// replace an earlier short hash, so a nonempty request scans to the end.
pub(crate) fn selected_containers(needed: &HashSet<&str>) -> HashMap<String, StoredShader> {
    if needed.is_empty() {
        return HashMap::new();
    }
    load_containers(Some(needed))
}

fn load_containers(needed: Option<&HashSet<&str>>) -> HashMap<String, StoredShader> {
    let Some(dir) = super::blobs::dir() else { return HashMap::new() };
    let Ok(file) = std::fs::File::open(dir.join(SHADERS_FILE)) else { return HashMap::new() };
    parse_shaders(BufReader::with_capacity(IO_BUFFER, file), needed).unwrap_or_default().0
}

#[cfg(test)]
mod replay_tests {
    use super::*;

    fn push(file: &mut Vec<u8>, bytes: &[u8]) {
        file.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        file.extend_from_slice(bytes);
    }

    fn container<'a>(stored: &'a HashMap<String, StoredShader>, bytes: &[u8]) -> &'a [u8] {
        let hash = blake3::hash(bytes);
        let StoredShader::Bytes(full, body) = &stored[&hash.to_hex()[..16]] else {
            panic!("replay should resolve shaders lazily");
        };
        assert_eq!(*full, hash);
        assert_eq!(body, bytes);
        body
    }

    #[test]
    fn replay_stops_at_every_torn_header_length_and_body() {
        let mut file = SHADERS_TAG.to_vec();
        let mut ends = vec![file.len()];
        let records = [b"first".as_slice(), b"", b"second", b"first"];
        for bytes in records {
            push(&mut file, bytes);
            ends.push(file.len());
        }
        for end in 0..=file.len() {
            let (stored, whole) = parse_shaders(&file[..end], None).unwrap();
            let complete = ends.partition_point(|&size| size <= end);
            assert_eq!(whole, ends[..complete].last().copied().unwrap_or(0) as u64);
            let bodies = &records[..complete.saturating_sub(1)];
            assert_eq!(stored.len(), bodies.len().min(3));
            for bytes in bodies {
                container(&stored, bytes);
            }
        }
        file[0] ^= 1;
        let (stored, whole) = parse_shaders(file.as_slice(), None).unwrap();
        assert!(stored.is_empty());
        assert_eq!(whole, 0);
    }

    #[test]
    fn selected_replay_keeps_only_requested_complete_containers() {
        assert!(selected_containers(&HashSet::new()).is_empty());
        let mut file = SHADERS_TAG.to_vec();
        push(&mut file, b"unused");
        push(&mut file, b"wanted");
        let complete = file.len();
        push(&mut file, b"last");
        let wanted = blake3::hash(b"wanted").to_hex();
        let last = blake3::hash(b"last").to_hex();
        let absent = blake3::hash(b"absent").to_hex();
        let needed = HashSet::from([&wanted[..16], &last[..16], &absent[..16]]);
        for end in 0..=file.len() {
            let (selected, whole) = parse_shaders(&file[..end], Some(&needed)).unwrap();
            let (_, unfiltered_whole) = parse_shaders(&file[..end], None).unwrap();
            assert_eq!(whole, unfiltered_whole);
            assert_eq!(selected.len(), usize::from(end >= complete) + usize::from(end == file.len()));
            if end >= complete {
                container(&selected, b"wanted");
            }
            if end == file.len() {
                container(&selected, b"last");
            }
        }
    }

    #[test]
    fn empty_runs_count_every_length_and_keep_their_place_in_file_order() {
        let mut file = SHADERS_TAG.to_vec();
        file.resize(file.len() + 4 * 65536, 0);
        push(&mut file, b"middle");
        push(&mut file, b"");
        push(&mut file, b"");
        let end = file.len();
        file.extend_from_slice(&[0; 3]);

        let mut seen = Vec::new();
        let whole = read_records(file.as_slice(), SHADERS_TAG, |body| {
            seen.push(std::mem::take(body));
            true
        })
        .unwrap();
        assert_eq!(whole, end as u64);
        assert_eq!(seen, [b"".as_slice(), b"middle", b""]);
        let (stored, whole) = parse_shaders(file.as_slice(), None).unwrap();
        assert_eq!(whole, end as u64);
        assert_eq!(stored.len(), 2);
        container(&stored, b"");
        container(&stored, b"middle");

        // An empty pipeline is invalid. Do not skip ahead to a later valid record.
        let mut pipelines = TAG.to_vec();
        push(&mut pipelines, b"");
        push(&mut pipelines, &Record::new(false).body());
        let (keys, saved) = index_records(pipelines.as_slice(), TAG, indexed_key).unwrap();
        assert!(keys.is_empty());
        assert_eq!(saved, TAG.len() as u64);
    }

    #[test]
    fn large_records_cross_buffers_and_read_errors_discard_partial_results() {
        struct Failed(io::ErrorKind);
        impl Read for Failed {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(self.0.into())
            }
        }

        let mut file = SHADERS_TAG.to_vec();
        for _ in 0..BATCH_RECORDS {
            push(&mut file, b"previous");
        }
        let previous = file.len();
        let bytes = vec![42; IO_BUFFER + 3];
        push(&mut file, &bytes);
        let (stored, whole) = parse_shaders(BufReader::with_capacity(31, file.as_slice()), None).unwrap();
        assert_eq!(whole, file.len() as u64);
        assert_eq!(stored.len(), 2);
        container(&stored, b"previous");
        container(&stored, &bytes);
        let hash = blake3::hash(b"previous").to_hex();
        let needed = HashSet::from([&hash[..16]]);
        for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::UnexpectedEof] {
            for end in [3, previous + 1, file.len() - 1, file.len()] {
                for filter in [None, Some(&needed)] {
                    let error = parse_shaders(file[..end].chain(Failed(kind)), filter).err().unwrap();
                    assert_eq!(error.kind(), kind);
                }
            }
        }
    }

    #[test]
    fn parallel_hashes_keep_the_last_buffer_for_each_key_across_batches() {
        let hash = blake3::hash(&[0; 2048]).to_hex();
        let needed = HashSet::from([&hash[..16]]);
        for (filter, count) in [(None, 128), (Some(&needed), 1)] {
            let mut stored = HashMap::new();
            for _ in 0..2 {
                let mut batch: Vec<_> = (0..257).map(|i| vec![(i % 128) as u8; 2048]).collect();
                // Equal bytes have equal hashes. Track allocations to tell which copy won.
                let last = batch.last().unwrap().as_ptr();
                index_shader_batch(&mut stored, &mut batch, 257 * 2048, 4, filter);
                assert!(batch.is_empty());
                assert_eq!(stored.len(), count);
                assert_eq!(container(&stored, &[0; 2048]).as_ptr(), last);
                for i in 1..count {
                    container(&stored, &[i as u8; 2048]);
                }
            }
        }
    }

    #[test]
    fn replay_hands_off_the_container_once_and_shares_the_result() {
        let bytes = b"stored vertex shader for replay".to_vec();
        let ptr = bytes.as_ptr();
        let mut stored = StoredShader::Bytes(blake3::hash(&bytes), bytes);

        let first = stored.resolve("vertex");
        assert_eq!(first.container.as_ptr(), ptr);
        assert!(matches!(&stored, StoredShader::Shared(shader) if Arc::ptr_eq(shader, &first)));
        let again = stored.resolve("pixel");
        assert!(Arc::ptr_eq(&again, &first));
        assert_eq!(again.stage, "vertex");

        let live = super::super::shader("vertex", b"stored vertex shader for replay");
        assert!(Arc::ptr_eq(&live, &first));
    }

    #[test]
    fn replay_reuses_a_title_shader_and_discards_the_duplicate_bytes() {
        let mut bytes = b"shader already supplied by title".to_vec();
        let live = super::super::shader("pixel", &bytes);
        let mut stored = StoredShader::Bytes(blake3::hash(&bytes), bytes.clone());
        bytes.fill(0);

        let replayed = stored.resolve("compute");
        assert_eq!(replayed.stage, "pixel");
        assert!(Arc::ptr_eq(&live, &replayed));
        assert_eq!(replayed.container, b"shader already supplied by title");
        assert!(matches!(stored, StoredShader::Shared(_)));
    }
}

/// The keys of the pipelines a draw of some run asked a quad mask variant
/// of.
pub(crate) fn quads() -> HashSet<String> {
    let Some(dir) = super::blobs::dir() else { return HashSet::new() };
    read_keys(&dir.join(QUADS_FILE))
}

/// The keys of the graphics pipelines actually drawn in earlier runs: on a
/// card of at most [`DRAWN_TRIM_CARD`], those drawn in the last
/// [`DRAWN_KEEP_RUNS`] runs ([`DRAWN_RUNS_FILE`]). With no figures (offline
/// preparation, or no card yet) every one.
pub(crate) fn drawn() -> HashSet<String> {
    let Some(dir) = super::blobs::dir() else { return HashSet::new() };
    import_drawn_from_env(dir);
    let keys = read_keys(&dir.join(DRAWN_FILE));
    let asked = std::env::var("LARP_DRAWN_KEEP_RUNS").ok();
    let Some(keep) = keep_runs(crate::cardmem::figures().map(|f| f.budget), asked.as_deref()) else {
        return keys;
    };
    if keys.is_empty() {
        return keys;
    }
    let (runs, run) = runs_and_this_run(dir);
    let (kept, trimmed) = trim_drawn(keys, &runs, run, keep);
    if trimmed > 0 {
        tracing::info!(
            kept = kept.len(),
            trimmed,
            run,
            keep,
            "pipelines: drawn preload kept to the last {keep} runs on a card of at most 12 GiB; the {trimmed} others \
             are made again from their blobs at their first draw (LARP_DRAWN_KEEP_RUNS=0 keeps all)"
        );
    }
    kept
}

/// Summary of an opt-in [`DRAWN_FILE`] import operation.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DrawnImportReport {
    pub(crate) imported: usize,
    pub(crate) duplicates: usize,
    pub(crate) invalid: usize,
    pub(crate) truncated: bool,
}

fn import_drawn_from_env(dir: &Path) {
    static DONE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    DONE.get_or_init(|| {
        let Some(raw) = std::env::var_os("LARP_DRAWN_IMPORT") else { return };
        let path = raw.to_string_lossy();
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return;
        }
        // Do not log the full source path (may contain personal directories/usernames).
        if let Err(e) = import_drawn_file(dir, Path::new(trimmed)) {
            tracing::warn!(kind = ?e.kind(), "pipelines: drawn import skipped due to I/O error");
        }
    });
}

/// Parses a single imported line into a canonical lowercase 32-hex [`Key`].
/// Returns `Ok(None)` for empty lines and `#` comments, `Ok(Some(key))` for
/// valid 32-digit hex keys (whitespace trimmed, case normalized), and
/// `Err(())` for anything malformed.
fn parse_imported_drawn_line(raw: &[u8]) -> Result<Option<Key>, ()> {
    let trimmed = raw.trim_ascii();
    if trimmed.is_empty() || trimmed.starts_with(b"#") {
        return Ok(None);
    }
    if trimmed.len() != 32 || !trimmed.iter().all(u8::is_ascii_hexdigit) {
        return Err(());
    }
    let mut normalized = [0u8; 32];
    for (dst, &src) in normalized.iter_mut().zip(trimmed.iter()) {
        *dst = src.to_ascii_lowercase();
    }
    let s = std::str::from_utf8(&normalized).expect("ASCII hex");
    Ok(Some(Key::of(s)))
}

fn read_and_merge_imported_drawn(
    mut reader: impl BufRead,
    existing: &mut HashSet<Key>,
    max_bytes: u64,
    max_lines: usize,
) -> (Vec<Key>, DrawnImportReport) {
    let mut report = DrawnImportReport::default();
    let mut added = Vec::new();
    let mut buf = Vec::with_capacity(DRAWN_IMPORT_MAX_LINE_BYTES + 2);
    let mut bytes_read = 0u64;
    let mut lines_read = 0usize;
    let mut warnings_logged = 0usize;
    let mut first_line = true;

    loop {
        if lines_read >= max_lines || bytes_read >= max_bytes {
            if reader.fill_buf().is_ok_and(|b| !b.is_empty()) {
                report.truncated = true;
            }
            break;
        }
        buf.clear();
        let remaining = max_bytes - bytes_read;
        let line_cap = remaining.min(DRAWN_IMPORT_MAX_LINE_BYTES as u64 + 1);
        let n = match (&mut reader).take(line_cap).read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                tracing::warn!(kind = ?e.kind(), "pipelines: drawn import stopped on read error");
                break;
            }
        };
        bytes_read = bytes_read.saturating_add(n as u64);

        let hit_line_cap = buf.len() > DRAWN_IMPORT_MAX_LINE_BYTES && !buf.ends_with(b"\n");
        if hit_line_cap {
            // Discard remainder of the overlong line while respecting max_bytes.
            while bytes_read < max_bytes {
                let to_read = (max_bytes - bytes_read).min(256) as usize;
                match reader.fill_buf() {
                    Ok([]) => break,
                    Ok(avail) => {
                        let slice = &avail[..avail.len().min(to_read)];
                        if let Some(pos) = slice.iter().position(|&b| b == b'\n') {
                            let consumed = pos + 1;
                            reader.consume(consumed);
                            bytes_read = bytes_read.saturating_add(consumed as u64);
                            break;
                        }
                        let consumed = slice.len();
                        reader.consume(consumed);
                        bytes_read = bytes_read.saturating_add(consumed as u64);
                    }
                    Err(_) => break,
                }
            }
            if bytes_read >= max_bytes && reader.fill_buf().is_ok_and(|b| !b.is_empty()) {
                report.truncated = true;
            }
            report.invalid += 1;
            if warnings_logged < DRAWN_IMPORT_WARN_LIMIT {
                warnings_logged += 1;
                tracing::warn!(line = lines_read + 1, "pipelines: drawn import skipped overlong line");
            }
            lines_read += 1;
            first_line = false;
            continue;
        }

        // If we hit the byte limit before reaching a newline and more bytes remain,
        // drop the truncated trailing fragment instead of miscounting/accepting it.
        if !buf.ends_with(b"\n") && bytes_read >= max_bytes && reader.fill_buf().is_ok_and(|b| !b.is_empty()) {
            report.truncated = true;
            break;
        }

        let mut line = buf.strip_suffix(b"\r\n").or_else(|| buf.strip_suffix(b"\n")).unwrap_or(&buf);
        if first_line {
            line = line.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(line);
            first_line = false;
        }
        lines_read += 1;

        match parse_imported_drawn_line(line) {
            Ok(None) => {}
            Ok(Some(key)) => {
                if existing.insert(key) {
                    added.push(key);
                    report.imported += 1;
                } else {
                    report.duplicates += 1;
                }
            }
            Err(()) => {
                report.invalid += 1;
                if warnings_logged < DRAWN_IMPORT_WARN_LIMIT {
                    warnings_logged += 1;
                    tracing::warn!(line = lines_read, "pipelines: drawn import skipped malformed line");
                }
            }
        }
    }

    (added, report)
}

fn read_existing_drawn_strict(path: &Path) -> io::Result<(Vec<Key>, HashSet<Key>)> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), HashSet::new())),
        Err(e) => return Err(e),
    };
    let seen = read_key_lines_as(BufReader::new(file), Key::of);
    let order = seen.iter().copied().collect();
    Ok((order, seen))
}

fn write_keys_atomic(target: &Path, existing: &[Key], added: &[Key]) -> io::Result<()> {
    let parent = target.parent().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no parent dir"))?;
    std::fs::create_dir_all(parent)?;
    let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let file_name = target.file_name().and_then(|n| n.to_str()).unwrap_or(DRAWN_FILE);
    let tmp = parent.join(format!("{file_name}.import.{}.{nonce}.tmp", std::process::id()));
    let write_res = (|| -> io::Result<()> {
        let mut out = BufWriter::new(std::fs::File::create(&tmp)?);
        for key in existing.iter().chain(added.iter()) {
            writeln!(out, "{key}")?;
        }
        out.flush()?;
        out.get_ref().sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(())
}

fn import_drawn_file_with_limits(
    dir: &Path,
    source: &Path,
    max_bytes: u64,
    max_lines: usize,
) -> io::Result<DrawnImportReport> {
    let source_file = std::fs::File::open(source)?;
    let target = dir.join(DRAWN_FILE);
    let mut disk = DISK.lock().unwrap_or_else(|e| e.into_inner());
    let (existing_order, mut existing_set) = read_existing_drawn_strict(&target)?;
    let (added, report) =
        read_and_merge_imported_drawn(BufReader::new(source_file), &mut existing_set, max_bytes, max_lines);
    if !added.is_empty() {
        write_keys_atomic(&target, &existing_order, &added)?;
        if let Some(disk) = disk.as_mut() {
            disk.drawn.extend(added.iter().copied());
        }
    }
    tracing::info!(
        imported = report.imported,
        duplicates = report.duplicates,
        invalid = report.invalid,
        truncated = report.truncated,
        "pipelines: drawn import complete (imported={}, duplicates={}, invalid={}, truncated={})",
        report.imported,
        report.duplicates,
        report.invalid,
        report.truncated,
    );
    Ok(report)
}

/// Secure, opt-in additive import of an external [`DRAWN_FILE`] into `dir`.
/// Does not modify `drawn-runs.txt`, preserves all local keys, and writes
/// atomically via a temporary file + sync + rename in the same directory.
#[allow(dead_code)]
pub(crate) fn import_drawn_file(dir: &Path, source: &Path) -> io::Result<DrawnImportReport> {
    import_drawn_file_with_limits(dir, source, DRAWN_IMPORT_MAX_BYTES, DRAWN_IMPORT_MAX_LINES)
}

/// How many runs [`drawn`] keeps for a card of `budget` (`None`: every key):
/// [`DRAWN_KEEP_RUNS`] or the count `asked` (`LARP_DRAWN_KEEP_RUNS`) on a card
/// of at most [`DRAWN_TRIM_CARD`]; never with no usable budget, nor when
/// `asked` is `0` (or `off`).
fn keep_runs(budget: Option<u64>, asked: Option<&str>) -> Option<u32> {
    let keep = match asked.map(str::trim) {
        Some("0" | "off" | "false" | "no") => return None,
        Some(v) => v.parse::<u32>().ok().filter(|&n| n > 0).unwrap_or(DRAWN_KEEP_RUNS),
        None => DRAWN_KEEP_RUNS,
    };
    budget.filter(|&b| b != 0 && b <= DRAWN_TRIM_CARD).map(|_| keep)
}

/// Whether a key last drawn in run `last` (`None`: before runs were kept,
/// counted as run 0) is among the last `keep` runs before run `run`.
fn recent(last: Option<u32>, run: u32, keep: u32) -> bool {
    run.saturating_sub(last.unwrap_or(0)) <= keep
}

/// `keys` less those not drawn recently ([`recent`]), and how many went.
fn trim_drawn(mut keys: HashSet<String>, runs: &HashMap<Key, u32>, run: u32, keep: u32) -> (HashSet<String>, usize) {
    let before = keys.len();
    keys.retain(|key| recent(runs.get(&Key::of(key)).copied(), run, keep));
    let trimmed = before - keys.len();
    (keys, trimmed)
}

/// A line of [`DRAWN_RUNS_FILE`]: a key and the run that drew it.
struct RunLine(Key, u32);

impl std::fmt::Display for RunLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.0, self.1)
    }
}

/// This run's number: one past the last [`DRAWN_RUNS_FILE`] names, fixed at
/// its first reading. Runs that draw nothing (and so write nothing) are not
/// counted.
static RUN: std::sync::OnceLock<u32> = std::sync::OnceLock::new();

/// [`DRAWN_RUNS_FILE`] read (the last run of each key) and this run's
/// number. The first reading of a run rewrites a file that has grown past
/// twice its keys, leaving out those older than [`DRAWN_RUNS_FORGET`] runs.
fn runs_and_this_run(dir: &Path) -> (HashMap<Key, u32>, u32) {
    let path = dir.join(DRAWN_RUNS_FILE);
    let (runs, lines) = read_runs(&path);
    let run = *RUN.get_or_init(|| {
        let run = runs.values().max().map_or(1, |&last| last.saturating_add(1));
        if lines > 2 * runs.len() + 4096
            && let Err(e) = rewrite_runs(&path, &runs, run)
        {
            tracing::debug!(error = %e, "pipelines: the drawn runs file could not be rewritten");
        }
        run
    });
    (runs, run)
}

fn this_run(dir: &Path) -> u32 {
    RUN.get().copied().unwrap_or_else(|| runs_and_this_run(dir).1)
}

/// Rewrites `path` with one line per key of `runs` drawn within the last
/// [`DRAWN_RUNS_FORGET`] runs before `run`: a whole new file, then renamed
/// over the old, so a kill leaves one or the other.
fn rewrite_runs(path: &Path, runs: &HashMap<Key, u32>, run: u32) -> io::Result<()> {
    let fresh = path.with_extension("txt.new");
    {
        let mut out = BufWriter::new(std::fs::File::create(&fresh)?);
        for (&key, &last) in runs {
            if recent(Some(last), run, DRAWN_RUNS_FORGET) {
                writeln!(out, "{}", RunLine(key, last))?;
            }
        }
        out.flush()?;
        out.get_ref().sync_data()?;
    }
    std::fs::rename(&fresh, path)
}

fn read_runs(path: &Path) -> (HashMap<Key, u32>, usize) {
    let Ok(file) = std::fs::File::open(path) else { return (HashMap::new(), 0) };
    read_run_lines(BufReader::new(file))
}

/// The last run of each key in `<32 hex digits> <run>` lines, and how many
/// lines read. As [`read_key_lines_as`]: a corrupt or overlong line is
/// passed over, LF, CRLF and an unterminated last line all read.
fn read_run_lines(mut reader: impl BufRead) -> (HashMap<Key, u32>, usize) {
    const MAX_LINE: usize = 32 + 1 + 10 + 2 + 1;
    let mut runs: HashMap<Key, u32> = HashMap::new();
    let mut lines = 0;
    let mut buf = Vec::with_capacity(MAX_LINE);
    loop {
        buf.clear();
        match (&mut reader).take(MAX_LINE as u64).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(MAX_LINE) => {
                if !buf.ends_with(b"\n") && reader.skip_until(b'\n').is_err() {
                    break;
                }
                continue;
            }
            Ok(_) => {}
        }
        let line = buf.strip_suffix(b"\r\n").or_else(|| buf.strip_suffix(b"\n")).unwrap_or(&buf);
        let Some((key, run)) = line.split_at_checked(32) else { continue };
        let Some(run) = run.strip_prefix(b" ") else { continue };
        if !key.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            || run.is_empty()
            || !run.iter().all(u8::is_ascii_digit)
        {
            continue;
        }
        let Some(run) = std::str::from_utf8(run).ok().and_then(|r| r.parse::<u32>().ok()) else { continue };
        lines += 1;
        let last = runs.entry(Key::of(std::str::from_utf8(key).expect("ASCII hex"))).or_insert(run);
        *last = (*last).max(run);
    }
    (runs, lines)
}

/// Wave 5L: host pipelines no draw has used for minutes, let go while the
/// card's memory is short, and made again in the background.
///
/// The driver puts a pipeline's shader code in the card's memory at its
/// first bind, in no pool, and keeps it there for as long as the pipeline
/// lives: over an hour or two of open-world play what no pool names grew by
/// 1.5 to 3 GB, none of it given back. One made and never bound has nothing
/// on the card.
///
/// [`Cold`] keeps each bound pipeline's last draw. Its sweep
/// ([`Cold::sweep`]) does nothing unless memory is short (`crate::cardmem`
/// `cold_pipelines_wanted`: streaming pressure 1 or more, a spill recovery,
/// or what no pool names past 30% of the budget of a card of at most
/// 12 GiB), at most once a second, and then lets go of at most
/// [`SWEEP_MOST`] pipelines, oldest first, none drawn within [`after_us`].
/// Compute, lasting and the culling chain's never enter it (`make`
/// `cold_pinned`), nor does one that was never bound: it holds nothing that
/// could be won, and what an earlier run drew and this one has not yet is
/// the next night's. (Up to 0.5 those went first, for nothing, and distant
/// lamps came late at dusk.) `make` holds each made pipeline in a
/// replaceable slot, empties it for a pipeline let go, keeps the host
/// pipeline past every recording and submission that may name it, drops it,
/// and has a worker make it again from its blob, unbound (`make::again`), so
/// that its next draw finds it made.
///
/// `LARP_COLD_PSO_EVICT` (`1`/`on`: while memory is short; `0`/`off`, the
/// default: nothing is let go, [`cold::when_from`] says why; `always`: whatever
/// the card's memory, for a test) and `LARP_COLD_PSO_AFTER_S` (seconds without
/// a draw: default [`cold::COLD_AFTER_S`], [`cold::OVER_COLD_AFTER_S`] past the
/// budget; at least [`cold::LEAST_AFTER_S`]).
pub(crate) mod cold {
    use crate::host::FastMap;
    use std::sync::OnceLock;

    use super::Key;

    /// Seconds without a draw before a pipeline may be let go. The title's
    /// day lasts 48 minutes: short of memory, but within the budget, most of
    /// a night's are kept through the day.
    pub(crate) const COLD_AFTER_S: u64 = 1200;
    /// [`COLD_AFTER_S`] while the card is past its budget, where the system
    /// moves the title's own memory out instead. Far past a scene that comes
    /// back every minute or two: each one drawn again costs a first bind.
    pub(crate) const OVER_COLD_AFTER_S: u64 = 300;
    /// The least `LARP_COLD_PSO_AFTER_S` honoured: below it a pipeline a
    /// scene draws every few minutes would be made again each time.
    pub(crate) const LEAST_AFTER_S: u64 = 30;
    /// The most a sweep lets go. The next one waits until these are gone and
    /// made again, half a minute and more.
    pub(crate) const SWEEP_MOST: usize = 512;
    /// The least time between two sweeps that look, in microseconds.
    pub(crate) const SWEEP_EVERY_US: u64 = 1_000_000;

    /// When cold pipelines are let go (`LARP_COLD_PSO_EVICT`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum When {
        Never,
        /// While the card's memory is short.
        Short,
        /// At every sweep, all there are: what the driver gives back can be
        /// read off a card with room.
        Always,
    }

    /// `LARP_COLD_PSO_EVICT` as `setting`: [`When::Never`] without one and for
    /// `0`/`off`/`false`/`no`, [`When::Always`] for `always`, else
    /// [`When::Short`].
    ///
    /// Nothing is let go by itself on any card: it gives no memory back and
    /// costs stutters. A drive of 1.5 km with a card held to 8 GB, and those
    /// not drawn for a minute let go: 723 pipelines gone and as much of the
    /// card in use as without (the driver keeps what it has), and 46 of them
    /// wanted by a draw before they were made again: 9 frames above 45 ms and
    /// up to 101, against 2 and 53.
    pub(crate) fn when_from(setting: Option<&str>) -> When {
        match setting.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            None | Some("" | "0" | "off" | "false" | "no") => When::Never,
            Some("always") => When::Always,
            _ => When::Short,
        }
    }

    /// [`when_from`] with the run's `LARP_COLD_PSO_EVICT`.
    pub(crate) fn when() -> When {
        // The unit tests follow what is let go, whatever the default.
        if cfg!(test) {
            return When::Short;
        }
        static WHEN: OnceLock<When> = OnceLock::new();
        *WHEN.get_or_init(|| {
            let asked = std::env::var("LARP_COLD_PSO_EVICT").ok();
            let when = when_from(asked.as_deref());
            tracing::info!(
                ?when,
                after_s = after_us(false) / 1_000_000,
                past_the_budget_after_s = after_us(true) / 1_000_000,
                "pipelines: those not drawn for minutes are let go while the card's memory is short, and made again \
                 in the background (LARP_COLD_PSO_EVICT, LARP_COLD_PSO_AFTER_S)"
            );
            when
        })
    }

    /// Whether cold pipelines may be let go at all.
    pub(crate) fn enabled() -> bool {
        when() != When::Never
    }

    /// The microseconds without a draw after which a pipeline may be let
    /// go, by `LARP_COLD_PSO_AFTER_S` as `setting` (whole seconds, at least
    /// [`LEAST_AFTER_S`]) or the default, with the card past its budget
    /// (`over`) or not.
    pub(crate) fn after_us_from(setting: Option<&str>, over: bool) -> u64 {
        let default = if over { OVER_COLD_AFTER_S } else { COLD_AFTER_S };
        let seconds = setting.and_then(|v| v.trim().parse::<u64>().ok()).map_or(default, |s| s.max(LEAST_AFTER_S));
        seconds.saturating_mul(1_000_000)
    }

    /// [`after_us_from`] with the run's `LARP_COLD_PSO_AFTER_S`.
    pub(crate) fn after_us(over: bool) -> u64 {
        static SETTING: OnceLock<Option<String>> = OnceLock::new();
        after_us_from(SETTING.get_or_init(|| std::env::var("LARP_COLD_PSO_AFTER_S").ok()).as_deref(), over)
    }

    /// The tracked pipelines by key (module comment): the handle and its
    /// last draw.
    pub(crate) struct Cold<H> {
        entries: FastMap<Key, (H, u64)>,
        candidates: Vec<(u64, Key)>,
        swept_us: Option<u64>,
    }

    impl<H> Default for Cold<H> {
        fn default() -> Self {
            Self { entries: FastMap::default(), candidates: Vec::new(), swept_us: None }
        }
    }

    impl<H> Cold<H> {
        /// The pipeline `key` was made (or bound first) at `now_us`, which
        /// counts as a draw. A make again replaces the old.
        pub(crate) fn made(&mut self, key: &str, handle: H, now_us: u64) -> Option<H> {
            self.entries.insert(Key::of(key), (handle, now_us)).map(|(h, _)| h)
        }

        /// A draw bound `key` at `now_us`.
        pub(crate) fn drawn(&mut self, key: &str, now_us: u64) {
            if let Some((_, last)) = self.entries.get_mut(&Key::of(key)) {
                *last = (*last).max(now_us);
            }
        }

        /// How many pipelines are tracked.
        pub(crate) fn len(&self) -> usize {
            self.entries.len()
        }

        /// One sweep at `now_us` (module comment): with `wanted` false (no
        /// memory pressure) nothing is looked at; else those not drawn for
        /// more than `after_us` go, oldest first, `most` of them at most.
        /// Each pipeline let go goes to `retire`, which must hold it until
        /// the card is done with it.
        pub(crate) fn sweep(
            &mut self, now_us: u64, after_us: u64, most: usize, wanted: bool, mut retire: impl FnMut(H),
        ) -> usize {
            if !wanted || self.swept_us.is_some_and(|at| now_us.saturating_sub(at) < SWEEP_EVERY_US) {
                return 0;
            }
            self.swept_us = Some(now_us);
            // Keep at most two batches of scratch even if an entire scene
            // goes cold together. Reuse it on subsequent pressure ticks.
            let cold = &mut self.candidates;
            cold.clear();
            for (&key, &(_, last)) in &self.entries {
                if now_us.saturating_sub(last) > after_us {
                    cold.push((last, key));
                    if cold.len() == 2 * SWEEP_MOST {
                        cold.select_nth_unstable_by_key(SWEEP_MOST, |&(last_us, _)| last_us);
                        cold.truncate(SWEEP_MOST);
                    }
                }
            }
            // The oldest first: only their last draws order them.
            if cold.len() > most {
                cold.select_nth_unstable_by_key(most, |&(last_us, _)| last_us);
                cold.truncate(most);
            }
            for &(_, key) in cold.iter() {
                if let Some((handle, _)) = self.entries.remove(&key) {
                    retire(handle);
                }
            }
            cold.len()
        }
    }
}

type Shaders = Vec<(&'static str, String)>;

/// One creation read back from the file.
pub(crate) struct Listed {
    /// Stage and container hash, as `Shader` has them.
    pub(crate) shaders: Shaders,
    /// Validated subobjects in file order. An empty stream is distinct from no stream.
    state: Option<Rc<Stream>>,
}

/// How many of `list` have a compute or pixel stage a W11 profile names
/// (`crate::uber_spec`): those whose host pipelines may make a twin.
pub(crate) fn profiled(list: &[Listed]) -> usize {
    let Some(profile) = crate::uber_spec::profile() else {
        return 0;
    };
    profiled_by(list, |hash| profile.assumptions(hash).is_some())
}

fn profiled_by(list: &[Listed], named: impl Fn(&str) -> bool) -> usize {
    list.iter()
        .filter(|l| l.shaders.iter().any(|(stage, hash)| matches!(*stage, "compute" | "pixel") && named(hash)))
        .count()
}

#[cfg(test)]
pub(super) fn replay_record(record: &Record) -> Listed {
    listed(&record.body(), &mut HashMap::new()).unwrap()
}

/// Adapted from @frizzynero's Whiskey v0.1.1. A previous draw predicts
/// alternate state only for the *entire* ordered set of graphics stages.
/// Collect families before selecting so a late draw can seed an earlier
/// creation. Borrow the names and return only bounded, distinct PSO keys.
pub(super) fn sibling_keys(list: &[Listed], drawn: &HashSet<String>, limit: usize) -> HashSet<String> {
    if limit == 0 || drawn.is_empty() {
        return HashSet::new();
    }
    let families: HashSet<_> = list.iter()
        .filter(|r| r.shaders.iter().any(|(stage, _)| *stage == "pixel") && drawn.contains(&r.key()))
        .map(|r| r.shaders.as_slice())
        .collect();
    let mut keys = HashSet::new();
    for record in list {
        if families.contains(record.shaders.as_slice()) {
            let key = record.key();
            if !drawn.contains(&key) && keys.insert(key) && keys.len() == limit {
                break;
            }
        }
    }
    keys
}

/// The reader shares byte-identical streams within one file. A pending
/// pipeline keeps the decoded state alive. The index only needs a weak
/// reference so a key lookup alone never pins a full description.
struct Stream {
    bytes: Box<[u8]>,
    decoded: std::cell::RefCell<Weak<GraphicsState>>,
}

impl Stream {
    fn new(bytes: &[u8]) -> Rc<Self> {
        Rc::new(Self { bytes: Box::from(bytes), decoded: Default::default() })
    }

    fn decode(bytes: &[u8]) -> Option<GraphicsState> {
        let mut at = Reader(bytes);
        let mut graphics = GraphicsState::default();
        while !at.0.is_empty() {
            let (kind, data) = at.subobject()?;
            if kind == INPUT_LAYOUT {
                let Some((names, elements)) = input_layout(data) else { continue };
                let layout =
                    D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: elements.as_ptr(), NumElements: elements.len() as u32 };
                let mut subobject = [0u64; 3];
                subobject[0] = u64::from(kind);
                // SAFETY: the layout fits at +8 of the 24 bytes; the state
                // copies the elements and their names (`names` and
                // `elements` live until after the call).
                unsafe {
                    subobject.as_mut_ptr().cast::<u8>().add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().write_unaligned(layout);
                    graphics.read(kind, subobject.as_ptr().cast());
                }
                drop(names);
            } else {
                // The type, then the data as the title had it at +4; the
                // room of the largest subobject, so a short record reads
                // zeros.
                let mut subobject = [0u8; 4 + 336];
                subobject[..4].copy_from_slice(&kind.to_le_bytes());
                let len = data.len().min(336);
                subobject[4..4 + len].copy_from_slice(&data[..len]);
                // SAFETY: a whole subobject of any type the state reads.
                unsafe { graphics.read(kind, subobject.as_ptr()) };
            }
        }
        Some(graphics)
    }
}

impl Listed {
    pub(crate) fn graphics(&self) -> Option<Arc<GraphicsState>> {
        let stream = self.state.as_ref()?;
        if let Some(state) = stream.decoded.borrow().upgrade() {
            return Some(state);
        }
        let state = Arc::new(Stream::decode(&stream.bytes)?);
        if Rc::strong_count(stream) > 1 {
            stream.decoded.replace(Arc::downgrade(&state));
        }
        Some(state)
    }

    /// The bytes [`Listed::graphics`] reads the state from.
    pub(super) fn stream(&self) -> Option<&[u8]> {
        self.state.as_ref().map(|stream| &*stream.bytes)
    }

    /// The key the title pipeline has across runs (`make::key_of`).
    pub(crate) fn key(&self) -> String {
        // Decode by value so key-only scans leave no Arc allocations behind.
        let graphics = self.state.as_ref().and_then(|stream| Stream::decode(&stream.bytes));
        record_key(&self.shaders, graphics.as_ref())
    }
}

/// An input layout's names and elements from a record's data.
fn input_layout(data: &[u8]) -> Option<(Vec<CString>, Vec<D3D12_INPUT_ELEMENT_DESC>)> {
    let mut at = Reader(data);
    let count = at.u32()?;
    let mut names = Vec::new();
    let mut fields = Vec::new();
    for _ in 0..count {
        let len = at.u32()? as usize;
        names.push(CString::new(at.bytes(len)?).ok()?);
        fields.push([at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?]);
    }
    let elements = names
        .iter()
        .zip(fields)
        .map(|(name, f)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(name.as_ptr().cast()),
            SemanticIndex: f[0],
            Format: DXGI_FORMAT(f[1] as i32),
            InputSlot: f[2],
            AlignedByteOffset: f[3],
            InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
            InstanceDataStepRate: f[5],
        })
        .collect();
    Some((names, elements))
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn subobject(&mut self) -> Option<(u32, &'a [u8])> {
        let kind = self.u32()?;
        let len = self.u32()?;
        Some((kind, self.bytes(len as usize)?))
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes(4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.bytes(8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
    }
}

/// Both readers use the same header. The remaining bytes belong to the stream.
fn header(body: &[u8]) -> Option<(Shaders, Option<&[u8]>)> {
    let mut at = Reader(body);
    let count = at.u8()?;
    let mut shaders = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let stage = *STAGES.get(usize::from(at.u8()?))?;
        shaders.push((stage, format!("{:016x}", at.u64()?)));
    }
    Some((shaders, (at.u8()? != 0).then_some(at.0)))
}

fn record_key(shaders: &[(&str, String)], graphics: Option<&GraphicsState>) -> String {
    super::make::key_of(shaders.iter().map(|(stage, hash)| (*stage, hash.as_str())), graphics)
}

/// The save index reuses the record buffer. Decode directly from that borrow.
fn indexed_key(body: &[u8]) -> Option<String> {
    let (shaders, bytes) = header(body)?;
    let graphics = match bytes {
        Some(bytes) => Some(Stream::decode(bytes)?),
        None => None,
    };
    Some(record_key(&shaders, graphics.as_ref()))
}

fn listed<'a>(body: &'a [u8], streams: &mut HashMap<&'a [u8], Rc<Stream>>) -> Option<Listed> {
    let (shaders, bytes) = header(body)?;
    let state = if let Some(bytes) = bytes {
        // Validate before interning so replay stops at the same record as the save index.
        let mut at = Reader(bytes);
        while !at.0.is_empty() {
            at.subobject()?;
        }
        Some(Rc::clone(streams.entry(bytes).or_insert_with(|| Stream::new(bytes))))
    } else {
        None
    };
    Some(Listed { shaders, state })
}

/// The records of a file's bytes, and the length up to the last whole one
/// (0 for a file of another tag, or none).
fn parse(bytes: &[u8]) -> (Vec<Listed>, u64) {
    // Borrow the keys from the input. Only complete stream bytes survive parsing.
    let mut streams = HashMap::new();
    let mut records = Vec::new();
    if !bytes.starts_with(TAG) {
        return (records, 0);
    }
    let mut at = Reader(&bytes[TAG.len()..]);
    let mut whole = TAG.len();
    while let Some(record) = at.u32().and_then(|len| Some((len, at.bytes(len as usize)?))).and_then(|(len, body)| {
        listed(body, &mut streams).map(|l| (len, l))
    }) {
        whole += 4 + record.0 as usize;
        records.push(record.1);
    }
    (records, whole as u64)
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    fn push(file: &mut Vec<u8>, shader: u64, state: Option<&[u8]>) {
        let mut record = Record::new(state.is_some());
        record.count = 1;
        record.shaders.push(0);
        record.shaders.extend_from_slice(&shader.to_le_bytes());
        record.state = state.map(<[u8]>::to_vec);
        let body = record.body();
        file.extend_from_slice(&(body.len() as u32).to_le_bytes());
        file.extend_from_slice(&body);
    }

    fn subobject(kind: u32, data: &[u8]) -> Vec<u8> {
        let mut out = kind.to_le_bytes().to_vec();
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn recorded_subobjects_keep_lengths_and_skip_null_layouts() {
        let mut record = Record::new(true);
        let mask = [9u32, 42];
        let element = D3D12_INPUT_ELEMENT_DESC {
            SemanticName: windows::core::PCSTR(c"POSITION".as_ptr().cast()),
            ..Default::default()
        };
        // Use a repr(C) stream header so the layout starts at byte eight.
        #[repr(C)]
        struct Layout(u64, D3D12_INPUT_LAYOUT_DESC);
        let mut stream = Layout(INPUT_LAYOUT as u64, D3D12_INPUT_LAYOUT_DESC::default());
        // SAFETY: the two complete subobjects and semantic name live through recording.
        unsafe {
            record.subobject(9, mask.as_ptr().cast(), std::mem::size_of_val(&mask));
            record.subobject(INPUT_LAYOUT, std::ptr::from_ref(&stream).cast(), size_of::<Layout>());
            stream.1.pInputElementDescs = &element;
            stream.1.NumElements = 1;
            record.subobject(INPUT_LAYOUT, std::ptr::from_ref(&stream).cast(), size_of::<Layout>());
        }
        let mut expected = subobject(9, &42u32.to_le_bytes());
        let mut data = [1u32.to_le_bytes(), 8u32.to_le_bytes()].concat();
        data.extend_from_slice(b"POSITION");
        data.extend_from_slice(&[0; 24]);
        expected.extend(subobject(INPUT_LAYOUT, &data));
        assert_eq!(record.state.unwrap(), expected);
    }

    #[test]
    #[ignore = "run alone with LARP_WARP=1 and a private LARP_TEST_COMPUTE_CONTAINER"]
    fn warp_preparation_keeps_drawn_history_without_opening_hardware() {
        use crate::shader_cache as cache;
        assert_eq!(std::env::var("LARP_WARP").as_deref(), Ok("1"));
        let bytes = std::fs::read(std::env::var_os("LARP_TEST_COMPUTE_CONTAINER").unwrap()).unwrap();
        let root = std::env::temp_dir().join(format!("larp-warp-history-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let mut file = TAG.to_vec();
        push(&mut file, 1, Some(&[]));
        let list = parse(&file).0;
        std::fs::write(root.join(FILE), file).unwrap();
        std::fs::write(root.join(DRAWN_FILE), list[0].key()).unwrap();
        super::super::use_pipeline_cache(root.clone());
        cache::use_shader_cache(root.join("shaders"));
        crate::shader_replace::open().unwrap();
        let _warp = cache::pipeline_host().unwrap();
        assert!(!crate::host::hardware_host_attempted());
        let needed = super::super::drawn_shaders_to_prepare();
        assert!(needed.contains(&list[0].shaders[0].1));
        let probed_history = crate::host::hardware_host_attempted();
        let cold = cache::warm_container(&bytes).unwrap();
        assert_eq!(cold.dxil, cache::warm_container(&bytes).unwrap().dxil);
        assert_eq!(cache::stats(), (1, 1));
        std::fs::remove_dir_all(root).unwrap();
        assert!(!probed_history, "drawn manifest opened hardware");
        assert!(!crate::host::hardware_host_attempted(), "translation cache opened hardware");
    }

    #[test]
    fn sibling_selection_is_bounded_by_distinct_states_of_a_drawn_pixel_family() {
        let record = |mask: u32, stages: &[(&'static str, &str)]| Listed {
            shaders: stages.iter().map(|&(stage, hash)| (stage, hash.to_owned())).collect(),
            state: Some(Stream::new(&subobject(9, &mask.to_le_bytes()))),
        };
        let mesh = ("mesh", "0123456789abcdef");
        let pixel = ("pixel", "fedcba9876543210");
        let family = [mesh, pixel];
        let list = [
            record(1, &family),
            record(1, &family),
            record(2, &[mesh, ("pixel", "9999999999999999")]),
            record(3, &[("vertex", mesh.1), pixel]),
            record(4, &[pixel, mesh]),
            record(5, &[mesh]),
            record(6, &family),
            record(7, &[mesh]),
            record(8, &family),
        ];
        let drawn = HashSet::from([list[7].key(), list[8].key()]);
        assert!(sibling_keys(&list, &drawn, 0).is_empty());
        assert!(sibling_keys(&list, &HashSet::new(), 2).is_empty());
        assert_eq!(sibling_keys(&list, &drawn, 1), HashSet::from([list[0].key()]));
        assert_eq!(sibling_keys(&list, &drawn, 32), HashSet::from([list[0].key(), list[6].key()]));
    }

    #[test]
    fn only_identical_streams_share_live_graphics_across_shaders() {
        let mut file = TAG.to_vec();
        let mut layout = 1u32.to_le_bytes().to_vec();
        layout.extend_from_slice(&8u32.to_le_bytes());
        layout.extend_from_slice(b"POSITION");
        for field in [0u32, 28, 0, 0, 0, 0] {
            layout.extend_from_slice(&field.to_le_bytes());
        }
        let mut stream = subobject(INPUT_LAYOUT, &layout);
        stream.extend(subobject(9, &42u32.to_le_bytes()));
        push(&mut file, 1, Some(&stream));
        push(&mut file, 2, Some(&stream));
        stream.extend(subobject(9, &73u32.to_le_bytes()));
        push(&mut file, 1, Some(&stream));

        let (records, whole) = parse(&file);
        assert_eq!(whole, file.len() as u64);
        let (keys, saved) = index_records(file.as_slice(), TAG, indexed_key).unwrap();
        assert_eq!(saved, whole);
        assert_eq!(keys, records.iter().map(Listed::key).collect());
        drop(file);
        let key = records[0].key();
        let stream = records[0].state.as_ref().unwrap();
        assert!(stream.decoded.borrow().ptr_eq(&Weak::new()));
        let first = records[0].graphics().unwrap();
        assert!(first.describe().contains("POSITION"));
        assert!(Arc::ptr_eq(&first, &records[1].graphics().unwrap()));
        assert_ne!(records[0].key(), records[1].key());
        assert_ne!(records[0].key(), records[2].key());
        let weak = Arc::downgrade(&first);
        drop(first);
        assert!(weak.upgrade().is_none());
        let rebuilt = records[0].graphics().unwrap();
        let shaders = records[0].shaders.iter().map(|(stage, hash)| (*stage, hash.as_str()));
        assert_eq!(super::super::make::key_of(shaders, Some(&rebuilt)), key);
    }

    #[test]
    fn empty_stream_and_absent_stream_stay_distinct() {
        let mut file = TAG.to_vec();
        push(&mut file, 1, None);
        push(&mut file, 1, Some(&[]));
        let (records, _) = parse(&file);
        assert!(records[0].graphics().is_none());
        assert_eq!(records[1].graphics().unwrap().describe(), GraphicsState::default().describe());
        assert_ne!(records[0].key(), records[1].key());
        let (keys, saved) = index_records(file.as_slice(), TAG, indexed_key).unwrap();
        assert_eq!(saved, file.len() as u64);
        assert_eq!(keys, HashSet::from([records[0].key(), records[1].key()]));
    }

    #[test]
    fn incomplete_subobject_stops_the_file_at_the_last_whole_record() {
        let mask = subobject(9, &42u32.to_le_bytes());
        for len in 1..mask.len() {
            let mut file = TAG.to_vec();
            push(&mut file, 1, Some(&mask));
            let valid = file.len();
            push(&mut file, 2, Some(&mask[..len]));
            push(&mut file, 3, Some(&mask));
            let (records, whole) = parse(&file);
            assert_eq!((records.len(), whole), (1, valid as u64));
            let (keys, saved) = index_records(file.as_slice(), TAG, indexed_key).unwrap();
            assert_eq!(saved, whole);
            assert_eq!(keys, HashSet::from([records[0].key()]));
        }
    }
}

/// Key, group and shaders of all creations a file holds ([`super::kin`]).
#[cfg(test)]
pub(super) fn families(file: &[u8]) -> Vec<(String, u64, u64)> {
    let of = |l: &Listed| {
        let state = super::make::state_of(&l.graphics().map(|g| g.describe()).unwrap_or_default());
        let (group, programs) = super::make::family(l.shaders.iter().map(|(stage, hash)| (*stage, hash.as_str())), state);
        (l.key(), group, programs)
    };
    parse(file).0.iter().map(of).collect()
}

/// Every creation the file holds; empty with no cache
/// folder or no file.
pub(crate) fn list() -> Vec<Listed> {
    let Some(dir) = super::blobs::dir() else { return Vec::new() };
    parse(&std::fs::read(dir.join(FILE)).unwrap_or_default()).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_profiled_compute_and_pixel_stages_count_as_twin_candidates() {
        let listed = |shaders: &[(&'static str, &str)]| Listed {
            shaders: shaders.iter().map(|&(stage, hash)| (stage, hash.to_owned())).collect(),
            state: None,
        };
        let list = [
            listed(&[("vertex", "aaaaaaaaaaaaaaaa"), ("pixel", "bbbbbbbbbbbbbbbb")]),
            listed(&[("compute", "bbbbbbbbbbbbbbbb")]),
            // A vertex stage is never specialized, even if its hash is named.
            listed(&[("vertex", "bbbbbbbbbbbbbbbb"), ("pixel", "cccccccccccccccc")]),
            listed(&[("compute", "dddddddddddddddd")]),
        ];
        assert_eq!(profiled_by(&list, |h| h == "bbbbbbbbbbbbbbbb"), 2);
        assert_eq!(profiled_by(&list, |_| false), 0);
        assert_eq!(profiled_by(&list, |_| true), 4);
    }

    #[test]
    fn saving_indexes_the_same_complete_shaders_as_replay() {
        for (count, len) in [(2, 8), (256, 2048)] {
            let mut bytes = SHADERS_TAG.to_vec();
            for i in 0..count {
                bytes.extend_from_slice(&(len as u32).to_le_bytes());
                bytes.extend_from_slice(&vec![i as u8; len]);
            }
            let whole = bytes.len() as u64;
            bytes.extend_from_slice(&[255, 255, 255, 255, 1, 2]);
            let (keys, saved) = index_records(bytes.as_slice(), SHADERS_TAG, |body| {
                Some(blake3::hash(body).to_hex()[..16].to_owned())
            }).unwrap();
            let (replay, read) = parse_shaders(bytes.as_slice(), None).unwrap();
            assert_eq!((saved, read), (whole, whole));
            assert_eq!((keys.len(), replay.len()), (count, count));
            for i in 0..count {
                let body = vec![i as u8; len];
                let hash = blake3::hash(&body).to_hex();
                assert!(keys.contains(&hash[..16]));
                let StoredShader::Bytes(full, container) = &replay[&hash[..16]] else {
                    panic!("parsing should leave the container unresolved");
                };
                assert_eq!(*full, blake3::hash(&body));
                assert_eq!(container, &body);
            }
        }
    }

    #[test]
    fn saving_stops_at_the_same_invalid_pipeline_as_replay() {
        let mut bytes = TAG.to_vec();
        for body in [Record::new(false).body(), vec![1, 255], Record::new(true).body()] {
            bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&body);
        }
        let (records, whole) = parse(&bytes);
        let (keys, saved) = index_records(bytes.as_slice(), TAG, indexed_key).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(keys, HashSet::from([records[0].key()]));
        assert_eq!(saved, whole);
    }

    #[test]
    fn pipeline_hints_accept_a_utf8_signature_only_at_byte_zero() {
        let a = "0123456789abcdef0123456789abcdef";
        let b = "fedcba9876543210fedcba9876543210";
        for ending in ["", "\n", "\r\n"] {
            let text = format!("\u{feff}{a}{ending}");
            let reader = BufReader::with_capacity(1, text.as_bytes());
            assert_eq!(read_key_lines(reader), HashSet::from([a.to_owned()]));
        }
        for prefix in ["", "\u{feff}", "\u{feff}\u{feff}"] {
            let text = format!("{prefix}{a}0\n\u{feff}{a}\n{b}");
            assert_eq!(read_key_lines(text.as_bytes()), HashSet::from([b.to_owned()]));
        }
    }

    #[test]
    fn embedded_signatures_reject_only_the_affected_hint() {
        let a = "0123456789abcdef0123456789abcdef";
        let b = "fedcba9876543210fedcba9876543210";
        let c = "11111111111111111111111111111111";
        for bad in [format!("\u{feff}{b}"), format!("{}\u{feff}{}", &b[..16], &b[16..])] {
            let text = format!("{a}\r\n{bad}\r\n{c}");
            assert_eq!(read_key_lines(text.as_bytes()), HashSet::from([a.to_owned(), c.to_owned()]));
        }
    }

    #[test]
    fn malformed_pipeline_hints_cannot_hide_later_drawn_or_quad_keys() -> io::Result<()> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("larp-hints-{}-{nonce}", std::process::id()));
        let a = "0123456789abcdef0123456789abcdef";
        let b = "fedcba9876543210fedcba9876543210";
        let mut bytes = format!("{a}\r\n{a}\nshort\n{}\n", a.to_uppercase()).into_bytes();
        bytes.extend([0xff, b'\n']);
        bytes.extend(std::iter::repeat_n(b'1', 64 * 1024));
        bytes.extend_from_slice(format!("{a}\n{a}{b}\n{b}").as_bytes());
        std::fs::write(&path, &bytes)?;
        let keys = read_keys(&path);
        assert_eq!(std::fs::read(&path)?, bytes);
        std::fs::remove_file(path)?;
        assert!(keys.contains(b), "a valid final line after invalid UTF-8 was lost");
        assert_eq!(keys, HashSet::from([a.to_owned(), b.to_owned()]));
        Ok(())
    }

    #[test]
    fn hint_scan_stops_on_a_read_error_without_accepting_the_incomplete_line() {
        struct Failed;
        impl Read for Failed {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("read stopped"))
            }
        }

        let a = "0123456789abcdef0123456789abcdef";
        let b = "fedcba9876543210fedcba9876543210";
        // The error arrives after 32 bytes but before an actual delimiter or EOF.
        for suffix in [b, &"x".repeat(128)] {
            let input = format!("{a}\n{suffix}");
            let reader = BufReader::with_capacity(3, input.as_bytes().chain(Failed));
            assert_eq!(read_key_lines(reader), HashSet::from([a.to_owned()]));
        }
    }

    #[test]
    fn packed_keys_round_trip_the_hex_the_files_hold() {
        let text = "0123456789abcdef00112233445566ff";
        let key = Key::of(text);
        assert_eq!(key.0[0], 0x01);
        assert_eq!(key.0[15], 0xff);
        assert_eq!(key.to_string(), text);
        assert_eq!(std::mem::size_of::<Key>(), 16, "no heap block per key");
        assert_eq!(std::mem::size_of::<ShaderKey>(), 8);
        // Every key `make` gives packs back to the same text.
        let made = super::super::make::key_of(std::iter::once(("vertex", "0123456789abcdef")), None);
        assert_eq!(Key::of(&made).to_string(), made);
        // Anything else still meets itself, and not a hex key.
        for odd in ["", "short", "0123456789ABCDEF0123456789ABCDEF", "0123456789abcdef0123456789abcdeg"] {
            assert_eq!(Key::of(odd), Key::of(odd));
            assert!(Key::of(odd) != Key::of("0123456789abcdef0123456789abcdef"), "{odd:?}");
        }
        // A container's packed hash is the one its logged hash packs to.
        let container = b"some container bytes";
        let logged = &blake3::hash(container).to_hex()[..16];
        assert!(ShaderKey::of_container(container) == ShaderKey::of(logged));
    }

    #[test]
    fn packed_key_files_read_as_the_text_ones() -> io::Result<()> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("larp-packed-keys-{}-{nonce}", std::process::id()));
        let one = Key::of(&format!("{:032x}", 1));
        let two = Key::of(&format!("{:032x}", 2));
        append_keys(&path, &[one, two, one])?;
        assert_eq!(std::fs::read_to_string(&path)?, format!("{one}\n{two}\n{one}\n"));
        assert_eq!(read_packed_keys(&path), HashSet::from([one, two]));
        assert_eq!(read_keys(&path), HashSet::from([one.to_string(), two.to_string()]));
        std::fs::remove_file(path)
    }

    #[test]
    fn text_keys_append_once_per_line_and_read_as_a_set() -> io::Result<()> {

        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("larp-keys-{}-{nonce}", std::process::id()));
        let one = format!("{:032x}", 1);
        let two = format!("{:032x}", 2);
        append_keys(&path, &[one.clone(), two.clone()])?;
        append_keys(&path, std::slice::from_ref(&one))?;
        assert_eq!(std::fs::read_to_string(&path)?, format!("{one}\n{two}\n{one}\n"));
        assert_eq!(read_keys(&path), HashSet::from([one, two]));
        std::fs::remove_file(path)
    }

    #[test]
    fn a_key_appended_after_a_torn_last_line_is_read_back() -> io::Result<()> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("larp-keys-torn-{}-{nonce}", std::process::id()));
        let whole = "0123456789abcdef0123456789abcdef";
        let last = "00112233445566778899aabbccddeeff";
        let next = "fedcba9876543210fedcba9876543210".to_owned();
        // Cut after the first newline, anywhere in the second key, or just before its newline.
        for end in 0..=last.len() {
            let prefix = format!("{whole}\n{}", &last[..end]);
            std::fs::write(&path, &prefix)?;
            append_keys(&path, std::slice::from_ref(&next))?;
            let after = read_keys(&path);
            let bytes = std::fs::read(&path)?;
            std::fs::remove_file(&path)?;
            assert!(after.contains(whole));
            assert!(after.contains(&next), "new key lost after {end} bytes of the last key");
            if end == last.len() {
                assert!(after.contains(last));
            }
            let separator = if end == 0 { "" } else { "\n" };
            assert_eq!(bytes, format!("{prefix}{separator}{next}\n").as_bytes());
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn an_unreadable_cache_is_not_treated_as_empty() -> std::io::Result<()> {
        use std::os::windows::fs::OpenOptionsExt;

        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-locked-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir)?;
        assert_eq!(load_disk(&dir)?.shaders_whole, 0);
        let shader = dir.join(SHADERS_FILE);
        let pipeline = dir.join(FILE);
        let shaders_whole = append(&shader, 0, SHADERS_TAG, [b"first".as_slice()].into_iter())?;
        let body = Record::new(false).body();
        let whole = append(&pipeline, 0, TAG, [body.as_slice()].into_iter())?;
        for path in [&pipeline, &shader] {
            let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(path)?;
            assert!(load_disk(&dir).is_err());
            drop(lock);
            let disk = load_disk(&dir)?;
            assert_eq!((disk.whole, disk.shaders_whole), (whole, shaders_whole));
            assert_eq!((disk.keys.len(), disk.shaders.len()), (1, 1));
        }
        std::fs::remove_file(shader)?;
        std::fs::remove_file(pipeline)?;
        std::fs::remove_dir(dir)
    }

    #[test]
    fn append_replaces_an_incomplete_tail_and_writes_the_tag_once() -> std::io::Result<()> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-created-{}-{nonce}", std::process::id()));
        std::fs::create_dir(&dir)?;
        let path = dir.join(SHADERS_FILE);
        let large = vec![3; 2 * 1024 * 1024];
        let whole = append(&path, 0, SHADERS_TAG, [large.as_slice()].into_iter())?;
        let mut expected = SHADERS_TAG.to_vec();
        expected.extend_from_slice(&(large.len() as u32).to_le_bytes());
        expected.extend_from_slice(&large);
        assert_eq!(whole, expected.len() as u64);
        std::fs::OpenOptions::new().append(true).open(&path)?.write_all(&[20, 0, 0, 0, 1, 2, 3, 4])?;
        let indexed = load_disk(&dir)?;
        assert_eq!(indexed.shaders_whole, whole);
        assert_eq!(indexed.shaders.len(), 1);
        let end = append(&path, indexed.shaders_whole, SHADERS_TAG, [b"ok".as_slice()].into_iter())?;
        expected.extend_from_slice(&[2, 0, 0, 0, b'o', b'k']);
        assert_eq!(end, expected.len() as u64);
        assert_eq!(std::fs::read(&path)?, expected);
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)
    }

    fn hex_key(n: u32) -> String {
        format!("{n:032x}")
    }

    #[test]
    fn run_lines_keep_each_keys_last_run_and_pass_over_corrupt_lines() {
        let one = hex_key(1);
        let two = hex_key(2);
        let text = format!(
            "{one} 3\n{two} 1\r\n{one} 7\n{one} 5\nnot a key 9\n{two}\n{two} x1\n{two}  2\n{} 4\n{two} 99999999999\n{two} 4",
            "A".repeat(32)
        );
        let (runs, lines) = read_run_lines(io::Cursor::new(text.into_bytes()));
        assert_eq!(lines, 5);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[&Key::of(&one)], 7);
        assert_eq!(runs[&Key::of(&two)], 4, "an unterminated last line reads too");
        // A line too long to be one is passed over without ending the scan.
        let long = format!("{one} 1{}\n{two} 6\n", "9".repeat(4096));
        let (runs, lines) = read_run_lines(io::Cursor::new(long.into_bytes()));
        assert_eq!((runs.len(), lines), (1, 1));
        assert_eq!(runs[&Key::of(&two)], 6);
    }

    #[test]
    fn only_tight_cards_trim_the_drawn_preload_and_it_can_be_turned_off() {
        const GIB: u64 = 1 << 30;
        // An RTX 4060 (7.0 GB budget) and a 12 GB card trim; a 16 GB RTX 4080 never.
        assert_eq!(keep_runs(Some(7 * GIB), None), Some(DRAWN_KEEP_RUNS));
        assert_eq!(keep_runs(Some(DRAWN_TRIM_CARD), None), Some(DRAWN_KEEP_RUNS));
        assert_eq!(keep_runs(Some(DRAWN_TRIM_CARD + 1), None), None);
        assert_eq!(keep_runs(Some(15 * GIB), Some("3")), None);
        // No figures (offline preparation) or no usable budget: every key.
        assert_eq!(keep_runs(None, None), None);
        assert_eq!(keep_runs(Some(0), None), None);
        // LARP_DRAWN_KEEP_RUNS.
        for off in ["0", " off ", "false", "no"] {
            assert_eq!(keep_runs(Some(7 * GIB), Some(off)), None, "{off:?}");
        }
        assert_eq!(keep_runs(Some(7 * GIB), Some(" 3 ")), Some(3));
        assert_eq!(keep_runs(Some(7 * GIB), Some("lots")), Some(DRAWN_KEEP_RUNS));
    }

    #[test]
    fn the_drawn_preload_keeps_the_last_runs_and_old_keys_age_out() {
        let keys: HashSet<String> = (0..5).map(hex_key).collect();
        // Key 0 has no run (drawn before runs were kept); key 4 was drawn in this run.
        let runs = HashMap::from([
            (Key::of(&hex_key(1)), 2),
            (Key::of(&hex_key(2)), 9),
            (Key::of(&hex_key(3)), 10),
            (Key::of(&hex_key(4)), 12),
        ]);
        let keep = 3;
        // Early runs keep even the keys with no run.
        let (kept, trimmed) = trim_drawn(keys.clone(), &runs, keep, keep);
        assert_eq!((kept.len(), trimmed), (5, 0));
        // Run 12: the last three runs are 9 to 11 (and this one).
        let (kept, trimmed) = trim_drawn(keys.clone(), &runs, 12, keep);
        assert_eq!(trimmed, 2);
        assert_eq!(kept, HashSet::from([hex_key(2), hex_key(3), hex_key(4)]));
        assert!(recent(Some(9), 12, 3) && !recent(Some(8), 12, 3));
        assert!(recent(None, 3, 3) && !recent(None, 4, 3));
        assert!(recent(Some(u32::MAX), 1, 0), "a run from the future is never trimmed");
    }

    #[test]
    fn the_runs_file_appends_reads_back_and_is_rewritten_without_the_forgotten() -> io::Result<()> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-drawn-runs-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(DRAWN_RUNS_FILE);
        let (a, b, c) = (Key::of(&hex_key(10)), Key::of(&hex_key(11)), Key::of(&hex_key(12)));
        append_keys(&path, &[RunLine(a, 1), RunLine(b, 1)])?;
        append_keys(&path, &[RunLine(a, 70), RunLine(c, 2)])?;
        assert_eq!(std::fs::read_to_string(&path)?, format!("{a} 1\n{b} 1\n{a} 70\n{c} 2\n"));
        let (runs, lines) = read_runs(&path);
        assert_eq!(lines, 4);
        assert_eq!(runs, HashMap::from([(a, 70), (b, 1), (c, 2)]));
        // Run 66: `b` (run 1) is past the 64 forgotten runs, `c` (run 2) not quite.
        rewrite_runs(&path, &runs, 66)?;
        let (rewritten, lines) = read_runs(&path);
        assert_eq!(lines, 2);
        assert_eq!(rewritten, HashMap::from([(a, 70), (c, 2)]));
        assert!(!dir.join("drawn-runs.txt.new").exists());
        std::fs::remove_file(path)?;
        std::fs::remove_dir(dir)
    }

    use super::cold::{
        COLD_AFTER_S, Cold, LEAST_AFTER_S, OVER_COLD_AFTER_S, SWEEP_EVERY_US, SWEEP_MOST, When,
        after_us_from, when_from,
    };

    const MINUTE_US: u64 = 60_000_000;
    const AFTER_US: u64 = 2 * MINUTE_US;

    #[test]
    fn no_cold_pipeline_is_let_go_without_memory_pressure() {
        let mut cold = Cold::default();
        for n in 0..100 {
            cold.made(&hex_key(n), n, 0);
        }
        // Level 0 on a card with room: an hour later, nothing.
        let mut retired = Vec::new();
        assert_eq!(cold.sweep(60 * MINUTE_US, AFTER_US, SWEEP_MOST, false, |h| retired.push(h)), 0);
        assert!(retired.is_empty());
        assert_eq!(cold.len(), 100);
    }

    #[test]
    fn under_pressure_only_stale_pipelines_go_and_to_the_retire_queue() {
        let mut cold = Cold::default();
        let now = 20 * MINUTE_US;
        // A cutscene's pipeline drawn 15 minutes ago, an interior's 6.
        cold.made(&hex_key(1), "cutscene", 5 * MINUTE_US);
        cold.made(&hex_key(2), "interior", 0);
        cold.drawn(&hex_key(2), 14 * MINUTE_US);
        // Drawn exactly the cold age ago, or a minute ago: hot.
        cold.made(&hex_key(3), "street", 0);
        cold.drawn(&hex_key(3), now - AFTER_US);
        cold.made(&hex_key(4), "car", now - MINUTE_US);
        // A draw never moves a last draw back.
        cold.drawn(&hex_key(1), 0);
        // The retire queue holds what goes until the submissions finish.
        let mut retiring = Vec::new();
        assert_eq!(cold.sweep(now, AFTER_US, SWEEP_MOST, true, |h| retiring.push(h)), 2);
        retiring.sort_unstable();
        assert_eq!(retiring, ["cutscene", "interior"]);
        assert_eq!(cold.len(), 2);
        // Drawn again, made again from its blob: tracked anew.
        assert!(cold.made(&hex_key(1), "cutscene again", now).is_none());
        assert_eq!(cold.len(), 3);
        // A shorter age lets the street's go a second later.
        assert_eq!(cold.sweep(now + SWEEP_EVERY_US, AFTER_US - MINUTE_US / 2, SWEEP_MOST, true, |h| retiring.push(h)), 1);
        assert_eq!(retiring.last(), Some(&"street"));
    }

    #[test]
    fn a_sweep_lets_go_of_the_oldest_first_at_most_once_a_second() {
        let mut cold = Cold::default();
        let count = SWEEP_MOST as u32 + 44;
        for n in 0..count {
            cold.made(&hex_key(n), n, u64::from(n));
        }
        let now = AFTER_US + 10 * MINUTE_US;
        let mut retired = Vec::new();
        assert_eq!(cold.sweep(now, AFTER_US, SWEEP_MOST, true, |h| retired.push(h)), SWEEP_MOST);
        retired.sort_unstable();
        assert_eq!(retired, (0..SWEEP_MOST as u32).collect::<Vec<_>>(), "the oldest draws first");
        // Within a second of the last look: nothing, whatever the pressure.
        assert_eq!(cold.sweep(now + SWEEP_EVERY_US - 1, AFTER_US, SWEEP_MOST, true, |_| unreachable!()), 0);
        assert_eq!(cold.sweep(now + SWEEP_EVERY_US, AFTER_US, SWEEP_MOST, true, |h| retired.push(h)), 44);
        assert_eq!(cold.len(), 0);
        // A sweep with no pressure does not count as a look.
        let mut cold = Cold::default();
        cold.made(&hex_key(0), 0, 0);
        assert_eq!(cold.sweep(now, AFTER_US, SWEEP_MOST, false, |_| unreachable!()), 0);
        assert_eq!(cold.sweep(now, AFTER_US, SWEEP_MOST, true, |_| {}), 1);
    }

    #[test]
    fn dusk_lets_the_days_pipelines_go_in_bounded_sweeps_and_keeps_every_night_one() {
        let mut cold = Cold::default();
        let dusk = 30 * MINUTE_US;
        // The afternoon's: 3,000 pipelines last drawn between minutes 5 and 15.
        let day = 3000u32;
        for n in 0..day {
            cold.made(&hex_key(n), n, 5 * MINUTE_US + u64::from(n) * 200_000);
        }
        // Dusk: 800 night pipelines made over the last 40 s, 200 drawn all day
        // long (the HUD, roads), and one last drawn 20 s inside the cold age
        // (longer than the sweeps take).
        for n in day..day + 800 {
            cold.made(&hex_key(n), n, dusk - 40_000_000 + u64::from(n - day) * 50_000);
        }
        for n in day + 800..day + 1000 {
            cold.made(&hex_key(n), n, 0);
            cold.drawn(&hex_key(n), dusk);
        }
        let edge = day + 1000;
        cold.made(&hex_key(edge), edge, dusk - AFTER_US + 20 * SWEEP_EVERY_US);
        // Under pressure, a sweep a second, each at most SWEEP_MOST, oldest first.
        let mut retired = Vec::new();
        let mut now = dusk;
        let mut sweeps = 0;
        loop {
            let before = retired.len();
            let gone = cold.sweep(now, AFTER_US, SWEEP_MOST, true, |h| retired.push(h));
            assert!(gone <= SWEEP_MOST);
            assert_eq!(cold.sweep(now + SWEEP_EVERY_US / 2, AFTER_US, SWEEP_MOST, true, |_| unreachable!()), 0);
            if gone == 0 {
                break;
            }
            let swept = &retired[before..];
            assert!(swept.iter().all(|&n| n < day), "only the day's go");
            let oldest = swept.iter().min().unwrap();
            assert!(retired[..before].iter().all(|n| n < oldest), "the older ones went first");
            sweeps += 1;
            now += SWEEP_EVERY_US;
        }
        assert_eq!(sweeps, (day as usize).div_ceil(SWEEP_MOST));
        retired.sort_unstable();
        assert_eq!(retired, (0..day).collect::<Vec<_>>());
        // Every night, hot and just-drawn pipeline stays: nothing made again.
        assert_eq!(cold.len(), 1001);
    }

    #[test]
    fn the_cold_switches_read_their_settings() {
        // LARP_COLD_PSO_EVICT: nothing goes by itself.
        for never in [None, Some(""), Some(" "), Some("0"), Some("off"), Some(" FALSE "), Some("no")] {
            assert_eq!(when_from(never), When::Never, "{never:?}");
        }
        for short in ["1", "on", " TRUE "] {
            assert_eq!(when_from(Some(short)), When::Short, "{short}");
        }
        assert_eq!(when_from(Some(" Always")), When::Always);
        // LARP_COLD_PSO_AFTER_S: 20 minutes, 5 past the budget, at least 30 s.
        assert_eq!(after_us_from(None, false), COLD_AFTER_S * 1_000_000);
        assert_eq!(after_us_from(None, true), OVER_COLD_AFTER_S * 1_000_000);
        assert_eq!(after_us_from(Some("600"), true), 600_000_000);
        assert_eq!(after_us_from(Some(" 240 "), false), 240_000_000);
        assert_eq!(after_us_from(Some("5"), false), LEAST_AFTER_S * 1_000_000);
        assert_eq!(after_us_from(Some("soon"), false), COLD_AFTER_S * 1_000_000);
    }

    fn temp_test_dir(label: &str) -> io::Result<std::path::PathBuf> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-drawn-import-{label}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    fn has_import_tmp(dir: &Path) -> bool {
        std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().contains(".import."))
    }

    #[test]
    fn drawn_import_accepts_valid_keys_normalizes_case_and_ignores_comments() -> io::Result<()> {
        let dir = temp_test_dir("valid")?;
        let src = dir.join("import.txt");
        let k1 = hex_key(0xabc1);
        let k2 = hex_key(0xdef2);
        let k3 = hex_key(0x3456);
        let content = format!(
            "\u{feff}# header comment\n\n   {}   \r\n  # indented comment\n{}\n{}",
            k1.to_ascii_uppercase(),
            k2,
            k3.to_ascii_uppercase(),
        );
        std::fs::write(&src, content)?;

        let report = import_drawn_file(&dir, &src)?;
        assert_eq!(report, DrawnImportReport { imported: 3, duplicates: 0, invalid: 0, truncated: false });
        assert_eq!(read_keys(&dir.join(DRAWN_FILE)), HashSet::from([k1, k2, k3]));
        assert!(!has_import_tmp(&dir));
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn drawn_import_deduplicates_against_existing_and_internal_duplicates() -> io::Result<()> {
        let dir = temp_test_dir("dedup")?;
        let target = dir.join(DRAWN_FILE);
        let src = dir.join("import.txt");
        let (k1, k2, k3) = (hex_key(1), hex_key(2), hex_key(3));
        std::fs::write(&target, format!("{k1}\n{k2}\n"))?;
        std::fs::write(&src, format!("{}\n{k3}\n{k3}\n{k1}\n", k2.to_ascii_uppercase()))?;

        let report = import_drawn_file(&dir, &src)?;
        assert_eq!(report, DrawnImportReport { imported: 1, duplicates: 3, invalid: 0, truncated: false });
        assert_eq!(read_keys(&target), HashSet::from([k1.clone(), k2.clone(), k3.clone()]));

        // Second import adds nothing and does not duplicate entries.
        let report2 = import_drawn_file(&dir, &src)?;
        assert_eq!(report2, DrawnImportReport { imported: 0, duplicates: 4, invalid: 0, truncated: false });
        let line_count = std::fs::read_to_string(&target)?.lines().count();
        assert_eq!(line_count, 3);
        assert!(!has_import_tmp(&dir));
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn drawn_import_skips_corrupt_lines_and_invalid_utf8_without_panicking() -> io::Result<()> {
        let dir = temp_test_dir("corrupt")?;
        let src = dir.join("import.txt");
        let (k1, k2) = (hex_key(10), hex_key(20));
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"# valid comment with symbols !@#$%\n");
        bytes.extend_from_slice(format!("{k1}\n").as_bytes());
        bytes.extend_from_slice(b"too-short\n");
        bytes.extend_from_slice(b"0123456789abcdef0123456789abcdeg\n");
        bytes.extend_from_slice(b"\xff\xfe\x80\n");
        bytes.extend_from_slice(&vec![b'a'; DRAWN_IMPORT_MAX_LINE_BYTES + 64]);
        bytes.extend_from_slice(b"\n");
        bytes.extend_from_slice(format!("{k2}\n").as_bytes());
        std::fs::write(&src, bytes)?;

        let report = import_drawn_file(&dir, &src)?;
        assert_eq!(report, DrawnImportReport { imported: 2, duplicates: 0, invalid: 4, truncated: false });
        assert_eq!(read_keys(&dir.join(DRAWN_FILE)), HashSet::from([k1, k2]));
        assert!(!has_import_tmp(&dir));
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn drawn_import_enforces_byte_and_line_bounds() -> io::Result<()> {
        let dir = temp_test_dir("bounds")?;
        let src = dir.join("import.txt");
        let keys: Vec<String> = (1..=5).map(hex_key).collect();
        let body = keys.iter().map(|k| format!("{k}\n")).collect::<String>();
        std::fs::write(&src, &body)?;

        // Line cap: only first 2 lines imported, truncated flagged.
        let report_lines = import_drawn_file_with_limits(&dir, &src, DRAWN_IMPORT_MAX_BYTES, 2)?;
        assert_eq!(report_lines, DrawnImportReport { imported: 2, duplicates: 0, invalid: 0, truncated: true });
        assert_eq!(read_keys(&dir.join(DRAWN_FILE)), HashSet::from([keys[0].clone(), keys[1].clone()]));

        // Byte cap: cuts mid-line 3; only first 2 complete lines fit inside cap.
        let dir2 = temp_test_dir("bounds-bytes")?;
        let src2 = dir2.join("import.txt");
        std::fs::write(&src2, &body)?;
        let cap = (2 * 33 + 10) as u64;
        let report_bytes = import_drawn_file_with_limits(&dir2, &src2, cap, DRAWN_IMPORT_MAX_LINES)?;
        assert_eq!(report_bytes, DrawnImportReport { imported: 2, duplicates: 0, invalid: 0, truncated: true });
        assert_eq!(read_keys(&dir2.join(DRAWN_FILE)), HashSet::from([keys[0].clone(), keys[1].clone()]));

        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(dir2);
        Ok(())
    }

    #[test]
    fn drawn_import_preserves_drawn_runs_and_allows_obsolete_keys() -> io::Result<()> {
        let dir = temp_test_dir("runs")?;
        let runs_path = dir.join(DRAWN_RUNS_FILE);
        let local = hex_key(100);
        let obsolete = hex_key(999);
        let runs_before = format!("{local} 12\n");
        std::fs::write(&dir.join(DRAWN_FILE), format!("{local}\n"))?;
        std::fs::write(&runs_path, &runs_before)?;

        let src = dir.join("import.txt");
        std::fs::write(&src, format!("{local}\n{obsolete}\n"))?;

        let report = import_drawn_file(&dir, &src)?;
        assert_eq!(report, DrawnImportReport { imported: 1, duplicates: 1, invalid: 0, truncated: false });
        // Session counters in drawn-runs.txt are never reset or modified.
        assert_eq!(std::fs::read_to_string(&runs_path)?, runs_before);
        // Both keys are stored, and tight-card eviction still trims the un-drawn obsolete key once run > keep.
        let stored = read_keys(&dir.join(DRAWN_FILE));
        assert_eq!(stored, HashSet::from([local.clone(), obsolete]));
        let (runs, _) = read_runs(&runs_path);
        let (kept, trimmed) = trim_drawn(stored, &runs, 13, DRAWN_KEEP_RUNS);
        assert_eq!((kept, trimmed), (HashSet::from([local]), 1));

        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn drawn_import_rolls_back_on_write_or_rename_failure() -> io::Result<()> {
        let dir = temp_test_dir("rollback")?;
        let target = dir.join(DRAWN_FILE);
        let local = hex_key(77);
        std::fs::write(&target, format!("{local}\n"))?;

        // Missing import source leaves existing local file intact.
        assert!(import_drawn_file(&dir, &dir.join("missing.txt")).is_err());
        assert_eq!(std::fs::read_to_string(&target)?, format!("{local}\n"));
        assert!(!has_import_tmp(&dir));

        // Renaming onto an existing directory fails cleanly and cleans up the temp file.
        let dir_target = dir.join("target-is-dir");
        std::fs::create_dir(&dir_target)?;
        assert!(write_keys_atomic(&dir_target, &[], &[Key::of(&hex_key(88))]).is_err());
        assert!(!has_import_tmp(&dir));

        // On Windows, an exclusively locked local file must fail instead of overwriting history.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let src = dir.join("import.txt");
            std::fs::write(&src, format!("{}\n", hex_key(89)))?;
            let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&target)?;
            assert!(import_drawn_file(&dir, &src).is_err());
            drop(lock);
            assert_eq!(std::fs::read_to_string(&target)?, format!("{local}\n"));
            assert!(!has_import_tmp(&dir));
        }

        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    fn temp_test_dir(label: &str) -> io::Result<std::path::PathBuf> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-drawn-import-{label}-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    fn has_import_tmp(dir: &Path) -> bool {
        std::fs::read_dir(dir)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().contains(".import."))
    }

    #[test]
    fn drawn_import_accepts_valid_keys_normalizes_case_and_ignores_comments() -> io::Result<()> {
        let dir = temp_test_dir("valid")?;
        let src = dir.join("import.txt");
        let k1 = hex_key(0xabc1);
        let k2 = hex_key(0xdef2);
        let k3 = hex_key(0x3456);
        let content = format!(
            "\u{feff}# header comment\n\n   {}   \r\n  # indented comment\n{}\n{}",
            k1.to_ascii_uppercase(),
            k2,
            k3.to_ascii_uppercase(),
        );
        std::fs::write(&src, content)?;

        let report = import_drawn_file(&dir, &src)?;
        assert_eq!(report, DrawnImportReport { imported: 3, duplicates: 0, invalid: 0, truncated: false });
        assert_eq!(read_keys(&dir.join(DRAWN_FILE)), HashSet::from([k1, k2, k3]));
        assert!(!has_import_tmp(&dir));
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn drawn_import_deduplicates_against_existing_and_internal_duplicates() -> io::Result<()> {
        let dir = temp_test_dir("dedup")?;
        let target = dir.join(DRAWN_FILE);
        let src = dir.join("import.txt");
        let (k1, k2, k3) = (hex_key(1), hex_key(2), hex_key(3));
        std::fs::write(&target, format!("{k1}\n{k2}\n"))?;
        std::fs::write(&src, format!("{}\n{k3}\n{k3}\n{k1}\n", k2.to_ascii_uppercase()))?;

        let report = import_drawn_file(&dir, &src)?;
        assert_eq!(report, DrawnImportReport { imported: 1, duplicates: 3, invalid: 0, truncated: false });
        assert_eq!(read_keys(&target), HashSet::from([k1.clone(), k2.clone(), k3.clone()]));

        // Second import adds nothing and does not duplicate entries.
        let report2 = import_drawn_file(&dir, &src)?;
        assert_eq!(report2, DrawnImportReport { imported: 0, duplicates: 4, invalid: 0, truncated: false });
        let line_count = std::fs::read_to_string(&target)?.lines().count();
        assert_eq!(line_count, 3);
        assert!(!has_import_tmp(&dir));
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn drawn_import_skips_corrupt_lines_and_invalid_utf8_without_panicking() -> io::Result<()> {
        let dir = temp_test_dir("corrupt")?;
        let src = dir.join("import.txt");
        let (k1, k2) = (hex_key(10), hex_key(20));
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"# valid comment with symbols !@#$%\n");
        bytes.extend_from_slice(format!("{k1}\n").as_bytes());
        bytes.extend_from_slice(b"too-short\n");
        bytes.extend_from_slice(b"0123456789abcdef0123456789abcdeg\n");
        bytes.extend_from_slice(b"\xff\xfe\x80\n");
        bytes.extend_from_slice(&vec![b'a'; DRAWN_IMPORT_MAX_LINE_BYTES + 64]);
        bytes.extend_from_slice(b"\n");
        bytes.extend_from_slice(format!("{k2}\n").as_bytes());
        std::fs::write(&src, bytes)?;

        let report = import_drawn_file(&dir, &src)?;
        assert_eq!(report, DrawnImportReport { imported: 2, duplicates: 0, invalid: 4, truncated: false });
        assert_eq!(read_keys(&dir.join(DRAWN_FILE)), HashSet::from([k1, k2]));
        assert!(!has_import_tmp(&dir));
        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn drawn_import_enforces_byte_and_line_bounds() -> io::Result<()> {
        let dir = temp_test_dir("bounds")?;
        let src = dir.join("import.txt");
        let keys: Vec<String> = (1..=5).map(hex_key).collect();
        let body = keys.iter().map(|k| format!("{k}\n")).collect::<String>();
        std::fs::write(&src, &body)?;

        // Line cap: only first 2 lines imported, truncated flagged.
        let report_lines = import_drawn_file_with_limits(&dir, &src, DRAWN_IMPORT_MAX_BYTES, 2)?;
        assert_eq!(report_lines, DrawnImportReport { imported: 2, duplicates: 0, invalid: 0, truncated: true });
        assert_eq!(read_keys(&dir.join(DRAWN_FILE)), HashSet::from([keys[0].clone(), keys[1].clone()]));

        // Byte cap: cuts mid-line 3; only first 2 complete lines fit inside cap.
        let dir2 = temp_test_dir("bounds-bytes")?;
        let src2 = dir2.join("import.txt");
        std::fs::write(&src2, &body)?;
        let cap = (2 * 33 + 10) as u64;
        let report_bytes = import_drawn_file_with_limits(&dir2, &src2, cap, DRAWN_IMPORT_MAX_LINES)?;
        assert_eq!(report_bytes, DrawnImportReport { imported: 2, duplicates: 0, invalid: 0, truncated: true });
        assert_eq!(read_keys(&dir2.join(DRAWN_FILE)), HashSet::from([keys[0].clone(), keys[1].clone()]));

        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(dir2);
        Ok(())
    }

    #[test]
    fn drawn_import_preserves_drawn_runs_and_allows_obsolete_keys() -> io::Result<()> {
        let dir = temp_test_dir("runs")?;
        let runs_path = dir.join(DRAWN_RUNS_FILE);
        let local = hex_key(100);
        let obsolete = hex_key(999);
        let runs_before = format!("{local} 12\n");
        std::fs::write(&dir.join(DRAWN_FILE), format!("{local}\n"))?;
        std::fs::write(&runs_path, &runs_before)?;

        let src = dir.join("import.txt");
        std::fs::write(&src, format!("{local}\n{obsolete}\n"))?;

        let report = import_drawn_file(&dir, &src)?;
        assert_eq!(report, DrawnImportReport { imported: 1, duplicates: 1, invalid: 0, truncated: false });
        // Session counters in drawn-runs.txt are never reset or modified.
        assert_eq!(std::fs::read_to_string(&runs_path)?, runs_before);
        // Both keys are stored, and tight-card eviction still trims the un-drawn obsolete key once run > keep.
        let stored = read_keys(&dir.join(DRAWN_FILE));
        assert_eq!(stored, HashSet::from([local.clone(), obsolete]));
        let (runs, _) = read_runs(&runs_path);
        let (kept, trimmed) = trim_drawn(stored, &runs, 13, DRAWN_KEEP_RUNS);
        assert_eq!((kept, trimmed), (HashSet::from([local]), 1));

        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }

    #[test]
    fn drawn_import_rolls_back_on_write_or_rename_failure() -> io::Result<()> {
        let dir = temp_test_dir("rollback")?;
        let target = dir.join(DRAWN_FILE);
        let local = hex_key(77);
        std::fs::write(&target, format!("{local}\n"))?;

        // Missing import source leaves existing local file intact.
        assert!(import_drawn_file(&dir, &dir.join("missing.txt")).is_err());
        assert_eq!(std::fs::read_to_string(&target)?, format!("{local}\n"));
        assert!(!has_import_tmp(&dir));

        // Renaming onto an existing directory fails cleanly and cleans up the temp file.
        let dir_target = dir.join("target-is-dir");
        std::fs::create_dir(&dir_target)?;
        assert!(write_keys_atomic(&dir_target, &[], &[Key::of(&hex_key(88))]).is_err());
        assert!(!has_import_tmp(&dir));

        // On Windows, an exclusively locked local file must fail instead of overwriting history.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let src = dir.join("import.txt");
            std::fs::write(&src, format!("{}\n", hex_key(89)))?;
            let lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(&target)?;
            assert!(import_drawn_file(&dir, &src).is_err());
            drop(lock);
            assert_eq!(std::fs::read_to_string(&target)?, format!("{local}\n"));
            assert!(!has_import_tmp(&dir));
        }

        let _ = std::fs::remove_dir_all(dir);
        Ok(())
    }
}
