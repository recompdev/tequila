//! Locate possible shader containers before reading their bodies. An archive can
//! carry its SGD5 signature after the records, and packed shaders precede raw
//! ones in the preparation order regardless of their offsets.
//!
//! [`read_ordered`] reads distinct files on a few threads at once and hands
//! back what each found in the order a single reader would have: files in
//! their listed order, each file's containers in [`visit`]'s.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use larp_game::sgd5;
use larp_shader::Container;
use memchr::memmem;

use super::MAX_FILE;

const BLOCK: usize = 1 << 20;
/// Files up to this size are read once, whole, and searched in memory; a
/// larger one is searched in [`BLOCK`]s and its candidates read again
/// ([`scan`]). Both find the same containers in the same order.
const WHOLE: usize = 8 << 20;

/// Extensions of files that never hold a shader container: media, text and
/// debug files. Archives, executables and files without an extension are
/// always read.
const NOT_SHADERS: [&str; 12] = ["bik", "wem", "bnk", "mp4", "dds", "png", "jpg", "json", "txt", "ini", "pdb", "log"];

/// Whether `path` is a file [`NOT_SHADERS`] says to pass over.
pub(super) fn never_holds_shaders(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| NOT_SHADERS.iter().any(|n| n.eq_ignore_ascii_case(e)))
}

/// How many files are read at once on `logical` processors: 2 to 4, the
/// rest are the translating workers'.
pub(super) fn readers(logical: usize) -> usize {
    (logical / 4).clamp(2, 4)
}

/// What a reader found in a file, in the file's own order.
pub(super) enum Found {
    /// A container not yet known when it was read, and its BLAKE3 hash.
    Container(Vec<u8>, blake3::Hash),
    /// The file is done: how reading it ended.
    End(io::Result<()>),
}

/// Containers of one file a reader may read ahead of the consumer.
const READ_AHEAD: usize = 64;

/// Reads `files` on up to `readers` threads and gives `consume` what each
/// holds, on this thread, in the order one reader would: file by file in
/// `files`' order (`consume`'s index), each file's containers in [`visit`]'s
/// order, then its [`Found::End`]. A container whose hash `known` already
/// has is not copied or sent (the consumer dedups the rest, in order). Stops
/// as soon as `consume` returns `false`. Returns the readers' time hashing.
pub(super) fn read_ordered(
    files: impl Iterator<Item = PathBuf>,
    readers: usize,
    known: &(dyn Fn(&blake3::Hash) -> bool + Sync),
    mut consume: impl FnMut(usize, &Path, Found) -> bool,
) -> io::Result<Duration> {
    type Job = (PathBuf, SyncSender<Found>);
    let hashing = AtomicU64::new(0);
    let stop = AtomicBool::new(false);
    let (jobs, queued) = mpsc::channel::<Job>();
    let queued = Mutex::new(queued);
    std::thread::scope(|scope| -> io::Result<()> {
        let mut spawned = 0;
        for n in 0..readers.max(1) {
            let (queued, stop, hashing) = (&queued, &stop, &hashing);
            let reader = move || loop {
                let job = queued.lock().unwrap_or_else(|e| e.into_inner()).recv();
                let Ok((path, out)) = job else { return };
                if stop.load(Ordering::Relaxed) {
                    continue;
                }
                let mut spent = Duration::ZERO;
                let read = visit(&path, |bytes| {
                    let began = Instant::now();
                    let hash = blake3::hash(&bytes);
                    spent += began.elapsed();
                    if known(&hash) {
                        return !stop.load(Ordering::Relaxed);
                    }
                    out.send(Found::Container(bytes.into_owned(), hash)).is_ok()
                });
                hashing.fetch_add(spent.as_nanos() as u64, Ordering::Relaxed);
                let _ = out.send(Found::End(read));
            };
            match std::thread::Builder::new().name(format!("larp-prepare-scan-{n}")).spawn_scoped(scope, reader) {
                Ok(_) => spawned += 1,
                Err(e) if spawned == 0 => return Err(e),
                Err(_) => break,
            }
        }
        // Jobs are taken in order, so the oldest pending file is always
        // being read (or done): draining it in order never waits on a
        // reader that waits on a later file's room.
        let lookahead = spawned * 2;
        let mut files = files;
        let mut pending: VecDeque<(PathBuf, Receiver<Found>)> = VecDeque::new();
        let mut index = 0;
        'files: loop {
            while pending.len() < lookahead {
                let Some(path) = files.next() else { break };
                let (out, found) = mpsc::sync_channel(READ_AHEAD);
                if jobs.send((path.clone(), out)).is_err() {
                    break;
                }
                pending.push_back((path, found));
            }
            let Some((path, found)) = pending.pop_front() else { break };
            loop {
                // A reader that went away mid-file (it panicked: the scope
                // says so when it ends) leaves the file unread.
                let next = found
                    .recv()
                    .unwrap_or_else(|_| Found::End(Err(io::Error::other("shader discovery reader stopped"))));
                let end = matches!(next, Found::End(_));
                if !consume(index, &path, next) {
                    break 'files;
                }
                if end {
                    break;
                }
            }
            index += 1;
        }
        // Readers still on a file see their receiver gone and end it.
        stop.store(true, Ordering::Relaxed);
        drop(jobs);
        drop(pending);
        Ok(())
    })?;
    Ok(Duration::from_nanos(hashing.into_inner()))
}
// Match larp-shader/src/dxbc.rs. Reject impossible tables before a large
// body can coalesce every other valid candidate into a single read.
const MAX_DXBC_PARTS: usize = 256;

fn reserve(buf: &mut Vec<u8>, size: usize) -> io::Result<()> {
    buf.try_reserve_exact(size)
        .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))
}

// Cover a marker at the last byte of a block, including the preceding
// kind and size in an SGD5 record or the rest of a raw DXBC header.
const BEFORE: usize = 6;
const AFTER: usize = 31;

// Nearby candidates share a read. Never split an overlapping pair:
// a nested marker must be visited only once, in its original order.
fn cover(spans: &mut Vec<Range<usize>>, bytes: Range<usize>) {
    if let Some(last) = spans.last_mut()
        && (bytes.start < last.end || bytes.end - last.start <= BLOCK)
    {
        last.end = last.end.max(bytes.end);
    } else {
        spans.push(bytes);
    }
}

// A small file and a candidate window use the same streaming paths. Stop
// before parsing the next container if the queue closes.
fn visit_slice(data: &[u8], packed: bool, emit: &mut impl FnMut(Cow<'_, [u8]>) -> bool) -> bool {
    if packed {
        return sgd5::unpacked(data).all(|bytes| emit(Cow::Owned(bytes)));
    }
    for at in memmem::find_iter(data, b"DXBC") {
        if let Ok(shader) = Container::parse(&data[at..])
            && !emit(Cow::Borrowed(shader.raw))
        {
            return false;
        }
    }
    true
}

/// Stop reading candidates as soon as the downstream queue declines a record.
pub(super) fn visit(path: &Path, mut emit: impl FnMut(Cow<'_, [u8]>) -> bool) -> io::Result<()> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    if len > MAX_FILE {
        return Ok(());
    }
    let len = len as usize;
    if len <= WHOLE {
        let mut data = Vec::new();
        reserve(&mut data, len)?;
        file.take(len as u64).read_to_end(&mut data)?;
        if sgd5::is_sgd5(&data) && !visit_slice(&data, true, &mut emit) {
            return Ok(());
        }
        visit_slice(&data, false, &mut emit);
        return Ok(());
    }
    scan(&mut file, len, emit)
}

fn scan(
    input: &mut (impl Read + Seek),
    mut len: usize,
    mut emit: impl FnMut(Cow<'_, [u8]>) -> bool,
) -> io::Result<()> {
    let mut raw = Vec::new();
    let mut packed = Vec::new();
    let mut archive = false;
    let mut buf = Vec::new();
    reserve(&mut buf, len.min(BLOCK + BEFORE + AFTER))?;
    let mut previous = 0;
    let mut start = 0usize;
    while start < len {
        let left = start.saturating_sub(BEFORE);
        let right = (start + BLOCK + AFTER).min(len);
        buf.drain(..left - previous);
        previous = left;
        // A file can shrink between metadata and either read. Only inspect
        // the bytes we received, including any complete records before EOF.
        let need = right - left - buf.len();
        if input.by_ref().take(need as u64).read_to_end(&mut buf)? < need {
            len = left + buf.len();
        }
        let until = (start + BLOCK).min(len);
        let data = &buf[..];
        archive = archive || sgd5::is_sgd5(data);
        let from = start - left;
        let markers = &data[from..(until - left + 3).min(data.len())];
        for pos in memmem::find_iter(markers, b"DXBC") {
            // Size is only a read hint. Container::parse still validates
            // the complete header, offsets and parts below.
            let at = start + pos;
            if len - at >= 32 {
                let word = from + pos + 24;
                let size = u32::from_le_bytes(data[word..word + 4].try_into().unwrap()) as usize;
                let parts =
                    u32::from_le_bytes(data[word + 4..word + 8].try_into().unwrap()) as usize;
                if (32..=len - at).contains(&size)
                    && parts <= MAX_DXBC_PARTS
                    && parts <= (size - 32) / 4
                {
                    cover(&mut raw, at..at + size);
                }
            }
        }
        for (offset, size) in sgd5::record_headers(data) {
            let at = left + offset;
            if (start..until).contains(&at) && size <= len - at {
                cover(&mut packed, at - BEFORE..at + size);
            }
        }
        start = until;
    }

    for (spans, is_packed) in [(&packed, true), (&raw, false)] {
        if is_packed && !archive {
            continue;
        }
        for range in spans {
            if range.start >= len {
                break;
            }
            input.seek(SeekFrom::Start(range.start as u64))?;
            let size = range.end.min(len) - range.start;
            buf.clear();
            reserve(&mut buf, size)?;
            if input.by_ref().take(size as u64).read_to_end(&mut buf)? < size {
                len = range.start + buf.len();
            }
            if !visit_slice(&buf, is_packed, &mut emit) {
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::sources;
    use super::*;
    use std::io::Cursor;

    fn scan(
        input: &mut (impl Read + Seek),
        len: usize,
        mut emit: impl FnMut(Cow<'_, [u8]>),
    ) -> io::Result<()> {
        super::scan(input, len, |bytes| {
            emit(bytes);
            true
        })
    }

    // Raw deflate containing the same empty DXBC as the small-file scan fixture.
    const PACKED: &[u8] = b"\x00\x32\x17\0\0\0\xe7\xdc\x0d\0\x17\0\0\0\x20\0\0\0\x73\x89\x70\x72\x66\xc0\x02\x14\xa0\x34\x00";

    fn raw(id: u8, size: usize) -> Vec<u8> {
        let mut data = vec![0; size];
        data[..4].copy_from_slice(b"DXBC");
        data[4] = id;
        data[24..28].copy_from_slice(&(size as u32).to_le_bytes());
        data
    }

    fn compare(data: &[u8]) -> Vec<Vec<u8>> {
        let expected: Vec<_> = sources(data)
            .into_iter()
            .filter_map(|source| source.bytes().map(Cow::into_owned))
            .collect();
        let mut got = Vec::new();
        scan(&mut Cursor::new(data), data.len(), |s| {
            got.push(s.into_owned())
        })
        .unwrap();
        assert_eq!(got, expected);
        got
    }

    #[test]
    fn packed_records_precede_raw_and_can_stop_both_scan_paths() -> io::Result<()> {
        let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("vodka-mixed-{}-{nonce}", std::process::id()));
        for padding in [0, BLOCK] {
            let mut data = raw(1, 32);
            data.extend_from_slice(PACKED);
            data.extend_from_slice(PACKED);
            data.resize(data.len() + padding, 0);
            data.extend_from_slice(b"SGD5");
            std::fs::write(&path, data)?;
            let mut ids = Vec::new();
            visit(&path, |bytes| {
                ids.push(bytes[4]);
                false
            })?;
            assert_eq!(ids, [0]);
            ids.clear();
            visit(&path, |bytes| {
                ids.push(bytes[4]);
                true
            })?;
            std::fs::remove_file(&path)?;
            assert_eq!(ids, [0, 0, 1]);
        }
        Ok(())
    }

    #[test]
    fn split_headers_and_late_archive_magic_keep_packed_then_raw_order() {
        for offset in [
            BLOCK - 31,
            BLOCK - 3,
            BLOCK - 1,
            BLOCK,
            BLOCK + 1,
            BLOCK + 5,
        ] {
            let mut data = vec![0; 3 * BLOCK + 2];
            data[..32].copy_from_slice(&raw(1, 32));
            data[offset..offset + 32].copy_from_slice(&raw(2, 32));
            let start = BLOCK + offset - BEFORE;
            data[start..start + PACKED.len()].copy_from_slice(PACKED);
            data[3 * BLOCK - 2..].copy_from_slice(b"SGD5");
            let got = compare(&data);
            assert_eq!(got, [raw(0, 32), raw(1, 32), raw(2, 32)]);
            data[3 * BLOCK - 2] = 0;
            assert_eq!(compare(&data).len(), 2);
        }
    }

    #[test]
    fn nested_and_repeated_raw_containers_are_emitted_once_per_offset() {
        let mut data = raw(1, 2 * BLOCK + 32);
        for at in [BLOCK - 1, BLOCK + 31, 2 * BLOCK] {
            data[at..at + 32].copy_from_slice(&raw(2, 32));
        }
        assert_eq!(compare(&data).len(), 4);
    }

    #[test]
    fn invalid_lengths_corrupt_bodies_and_incomplete_tails_do_not_hide_valid_records() {
        let mut data = vec![0; BLOCK + 512];
        data[..4].copy_from_slice(b"SGD5");
        data[16..48].copy_from_slice(&raw(1, 32));
        data[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
        data[64..96].copy_from_slice(&raw(2, 32));
        data[92..96].copy_from_slice(&1u32.to_le_bytes());
        data[128..128 + PACKED.len()].copy_from_slice(PACKED);
        data[146] = 0xff;
        data[BLOCK..BLOCK + 32].copy_from_slice(&raw(3, 32));
        data.extend_from_slice(&PACKED[..PACKED.len() - 1]);
        assert_eq!(compare(&data), [raw(3, 32)]);
        data.extend_from_slice(b"DXBC");
        compare(&data);
    }

    #[test]
    fn dense_input_handles_short_reads_without_requesting_the_whole_file() {
        struct ShortReads(Cursor<Vec<u8>>);
        impl Read for ShortReads {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                assert!(buf.len() <= BLOCK + BEFORE + AFTER);
                let len = buf.len().min(8191);
                self.0.read(&mut buf[..len])
            }
        }
        impl Seek for ShortReads {
            fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
                self.0.seek(pos)
            }
        }

        let data = raw(7, 16384).repeat(192);
        let len = data.len();
        let mut input = ShortReads(Cursor::new(data));
        let mut count = 0;
        scan(&mut input, len, |s| {
            assert_eq!(s.len(), 16384);
            count += 1;
        })
        .unwrap();
        assert_eq!(count, 192);
    }

    #[test]
    fn invalid_part_count_does_not_force_a_whole_file_reread() {
        let mut data = vec![0; 3 * BLOCK];
        data[..4].copy_from_slice(b"DXBC");
        data[24..28].copy_from_slice(&(3 * BLOCK as u32).to_le_bytes());
        data[BLOCK..BLOCK + 32].copy_from_slice(&raw(1, 32));
        data[2 * BLOCK..2 * BLOCK + 32].copy_from_slice(&raw(2, 32));
        // 257 offsets fit in the declared body but exceed the parser's limit.
        for count in [257u32, u32::MAX] {
            data[28..32].copy_from_slice(&count.to_le_bytes());
            assert!(Container::parse(&data).is_err());
            let mut input = Cursor::new(&data);
            let mut ids = Vec::new();
            scan(&mut input, data.len(), |bytes| ids.push(bytes[4])).unwrap();
            assert_eq!(ids, [1, 2]);
            assert_eq!(input.position(), (2 * BLOCK + 32) as u64);
        }
    }

    #[test]
    fn only_media_text_and_debug_files_are_passed_over() {
        for skipped in ["a.bik", "b.WEM", "c.bnk", "d.mp4", "e.dds", "f.png", "g.jpg", "h.json", "i.txt", "j.ini", "k.pdb", "l.Log"] {
            assert!(never_holds_shaders(Path::new(skipped)), "{skipped}");
        }
        for read in ["game.exe", "x64a.rpf", "data.pak", "archive", "update/update.rpf", "lib.dll", "shaders.bin", "a.bik.rpf"] {
            assert!(!never_holds_shaders(Path::new(read)), "{read}");
        }
        assert_eq!((readers(1), readers(8), readers(12), readers(64)), (2, 2, 3, 4));
    }

    /// Temporary files, removed when dropped.
    struct Files(PathBuf, Vec<PathBuf>);

    impl Files {
        fn new(label: &str, contents: &[Vec<u8>]) -> Self {
            let nonce = std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos();
            let dir = std::env::temp_dir().join(format!("vodka-{label}-{}-{nonce}", std::process::id()));
            std::fs::create_dir(&dir).unwrap();
            let paths = contents
                .iter()
                .enumerate()
                .map(|(i, data)| {
                    let path = dir.join(format!("{i:03}"));
                    std::fs::write(&path, data).unwrap();
                    path
                })
                .collect();
            Files(dir, paths)
        }
    }

    impl Drop for Files {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// What `read_ordered` gives with `readers`, deduplicated as the scan
    /// does: (file, container id) in order, and the ends per file.
    fn ordered(files: &Files, readers: usize) -> (Vec<(usize, Vec<u8>)>, Vec<usize>) {
        let seen = std::sync::RwLock::new(std::collections::HashSet::new());
        let known = |hash: &blake3::Hash| seen.read().unwrap().contains(hash);
        let (mut got, mut ends) = (Vec::new(), Vec::new());
        read_ordered(files.1.iter().cloned(), readers, &known, |index, path, found| {
            assert_eq!(path, files.1[index]);
            match found {
                Found::Container(bytes, hash) => {
                    assert_eq!(hash, blake3::hash(&bytes));
                    if seen.write().unwrap().insert(hash) {
                        got.push((index, bytes));
                    }
                }
                Found::End(read) => {
                    read.unwrap();
                    ends.push(index);
                }
            }
            true
        })
        .unwrap();
        (got, ends)
    }

    #[test]
    fn parallel_readers_keep_the_single_reader_order_and_dedup() {
        // Many files of varied sizes (a windowed one too), with containers
        // repeated within and across files.
        let contents: Vec<Vec<u8>> = (0..40u8)
            .map(|i| {
                let mut data = Vec::new();
                for j in 0..(i % 7) {
                    data.extend(raw(i.wrapping_mul(3).wrapping_add(j) % 23, 32 + usize::from(j) * 4));
                    data.extend(raw(j, 32));
                }
                if i == 17 {
                    data.resize(WHOLE + 3 * BLOCK, 0);
                    data.extend(raw(200, 64));
                }
                data
            })
            .collect();
        let files = Files::new("ordered", &contents);
        let serial = ordered(&files, 1);
        // What one plain pass over the files finds, in order.
        let mut expected = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (index, path) in files.1.iter().enumerate() {
            visit(path, |bytes| {
                if seen.insert(blake3::hash(&bytes)) {
                    expected.push((index, bytes.into_owned()));
                }
                true
            })
            .unwrap();
        }
        assert_eq!(serial.0, expected);
        assert_eq!(serial.1, (0..40).collect::<Vec<_>>());
        assert!(serial.0.iter().any(|(_, bytes)| bytes[4] == 200));
        for readers in [2, 3, 4, 8] {
            for _ in 0..4 {
                assert_eq!(ordered(&files, readers), serial, "{readers} readers");
            }
        }
    }

    #[test]
    fn a_consumer_can_stop_parallel_readers_mid_file() {
        let contents: Vec<Vec<u8>> = (0..12u8).map(|i| (0..200u8).flat_map(|j| raw(j ^ i, 32)).collect()).collect();
        let files = Files::new("stop", &contents);
        let known = |_: &blake3::Hash| false;
        for stop_after in [1, 150, 450] {
            let mut taken = 0;
            read_ordered(files.1.iter().cloned(), 4, &known, |_, _, found| {
                if matches!(found, Found::Container(..)) {
                    taken += 1;
                }
                taken < stop_after
            })
            .unwrap();
            assert_eq!(taken, stop_after);
        }
        // Nothing to read.
        read_ordered(std::iter::empty(), 4, &known, |_, _, _| unreachable!()).unwrap();
    }

    #[test]
    fn a_missing_file_ends_with_its_error_and_the_rest_are_read() {
        let files = Files::new("missing", &[raw(1, 32), raw(2, 32)]);
        let mut paths = files.1.clone();
        paths.insert(1, files.0.join("gone"));
        let known = |_: &blake3::Hash| false;
        let mut seen = Vec::new();
        read_ordered(paths.into_iter(), 2, &known, |index, _, found| {
            seen.push(match found {
                Found::Container(bytes, _) => (index, Some(bytes[4]), true),
                Found::End(read) => (index, None, read.is_ok()),
            });
            true
        })
        .unwrap();
        assert_eq!(seen, [(0, Some(1), true), (0, None, true), (1, None, false), (2, Some(2), true), (2, None, true)]);
    }

    #[test]
    fn a_file_read_whole_finds_what_the_windowed_scan_finds() -> io::Result<()> {
        for padding in [BLOCK, 3 * BLOCK] {
            let mut data = raw(1, 32);
            data.extend_from_slice(PACKED);
            data.resize(padding, 0);
            data.extend(raw(2, 48));
            data.extend_from_slice(PACKED);
            data.extend(b"SGD5");
            assert!(data.len() > BLOCK && data.len() <= WHOLE);
            let files = Files::new("whole", std::slice::from_ref(&data));
            let mut whole = Vec::new();
            visit(&files.1[0], |bytes| {
                whole.push(bytes.into_owned());
                true
            })?;
            assert_eq!(whole, compare(&data));
        }
        Ok(())
    }

    #[test]
    fn failed_buffer_growth_is_reported_as_out_of_memory() {
        let err = reserve(&mut Vec::new(), usize::MAX).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::OutOfMemory);
    }

    #[test]
    fn truncation_on_either_pass_preserves_complete_records() {
        struct Shrinking(Cursor<Vec<u8>>);
        impl Read for Shrinking {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                self.0.read(buf)
            }
        }
        impl Seek for Shrinking {
            fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
                self.0.get_mut().truncate(BLOCK + 63);
                self.0.seek(pos)
            }
        }

        let mut data = vec![0; BLOCK];
        data.extend(raw(1, 32));
        data.extend(raw(2, 32));
        let mut prefix = Cursor::new(&data[..data.len() - 1]);
        let mut first = Vec::new();
        scan(&mut prefix, data.len(), |s| first.push(s.into_owned())).unwrap();
        assert_eq!(first, [raw(1, 32)]);
        let len = data.len();
        let mut second = Vec::new();
        scan(&mut Shrinking(Cursor::new(data)), len, |s| {
            second.push(s.into_owned())
        })
        .unwrap();
        assert_eq!(second, first);
    }
}
