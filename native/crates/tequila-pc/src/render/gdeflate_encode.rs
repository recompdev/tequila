//! Optional PC cache producer. Set LARP_PC_GDEFLATE_ENCODE=1 before starting
//! either mode. Only Live::try_submit belongs on a frame or simulation thread.
//! Missing codec, pressure, oversized work and a full queue leave the normal
//! read path in charge. The cache owns keys, persistence and invalidation.
//! Live admits four queued reads up to 16 MiB each, with one in progress.
//! Live footprints must be smaller than 8 MiB. Offline units may be up to
//! 256 MiB. Split larger archive ranges at the source.
//!
//! One payload is one DirectStorage request. Give the cache writer the length
//! separately and store the stream unchanged (compression format 1, or an LZ4
//! frame with LARP_PC_FAST_CACHE_CODEC=lz4, see fast_codec).

use std::borrow::Cow;
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{
    AtomicBool,
    Ordering::{AcqRel, Acquire, Release},
};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, Interface, s};
use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use super::fast_codec::{Encoder, Format};
use super::{files_tiles, limit};

pub(crate) fn enabled() -> bool {
    std::env::var_os("LARP_PC_GDEFLATE_ENCODE").is_some_and(|v| v == "1")
}

// dstorage.h, IDStorageCompressionCodec. Keep the owned reference local to
// the calling thread. In particular, no codec is shared with offline work.
#[repr(C)]
struct Methods {
    base: IUnknown_Vtbl,
    compress: unsafe extern "system" fn(*mut c_void, *const u8, usize, i32, *mut u8, usize, *mut usize) -> HRESULT,
    decompress: unsafe extern "system" fn(*mut c_void, *const u8, usize, *mut u8, usize, *mut usize) -> HRESULT,
    bound: unsafe extern "system" fn(*mut c_void, usize) -> usize,
}

struct Module(HMODULE);

impl Module {
    fn load(dir: &Path, name: &str) -> Option<Self> {
        if !dir.is_absolute() || dir.as_os_str().as_encoded_bytes().contains(&0) {
            return None;
        }
        let path = HSTRING::from(dir.join(name).as_os_str());
        let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        // SAFETY: absolute, terminated path in a caller-supplied trusted installation directory.
        unsafe { LoadLibraryExW(&path, None, flags) }.ok().map(Self)
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        // SAFETY: matching reference from LoadLibraryExW.
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

pub(crate) struct Codec {
    // Fields drop in declaration order. Release the COM object before either DLL.
    object: IUnknown,
    _loader: Option<Module>,
    _core: Module,
}

impl Codec {
    pub(crate) fn open(dir: &Path) -> Option<Self> {
        type Create = unsafe extern "system" fn(u8, u32, *const GUID, *mut *mut c_void) -> HRESULT;
        const IID: GUID = GUID::from_u128(0x84ef5121_9b43_4d03_b5c1_cc34606b262d);
        let core = Module::load(dir, "dstoragecore.dll")?;
        // Some distributions export the factory through dstorage.dll,
        // which requires the matching core to be resident first.
        let factory = |module: &Module| {
            // SAFETY: live module and static export name.
            unsafe { GetProcAddress(module.0, s!("DStorageCreateCompressionCodec")) }
        };
        let mut loader = None;
        let proc = factory(&core).or_else(|| {
            loader = Module::load(dir, "dstorage.dll");
            factory(loader.as_ref()?)
        })?;
        // SAFETY: signature of DStorageCreateCompressionCodec in dstorage.h.
        let create: Create = unsafe { std::mem::transmute(proc) };
        let mut raw = std::ptr::null_mut();
        // SAFETY: GDeflate, one thread, valid interface id and output slot.
        if unsafe { create(1, 1, &IID, &mut raw) }.is_err() || raw.is_null() {
            return None;
        }
        // SAFETY: the returned owned interface inherits IUnknown.
        let object = unsafe { IUnknown::from_raw(raw) };
        Some(Self { object, _loader: loader, _core: core })
    }

    fn methods(&self) -> &Methods {
        // SAFETY: open requested this exact interface and holds its DLLs alive.
        unsafe { &**self.object.as_raw().cast::<*const Methods>() }
    }

    pub(crate) fn compress(&mut self, bytes: &[u8], level: i32) -> io::Result<Vec<u8>> {
        let this = self.object.as_raw();
        let methods = self.methods();
        // SAFETY: live, exclusively used codec, validated nonempty request.
        let bound = unsafe { (methods.bound)(this, bytes.len()) };
        // The codec may reserve a full 64 KiB tile plus overhead even for
        // the smallest mip. Reject implausible sizes before allocating.
        if bound == 0 || bound > 2 * bytes.len().next_multiple_of(64 << 10) {
            return Err(io::Error::other("invalid GDeflate bound"));
        }
        let mut out = Vec::new();
        out.try_reserve_exact(bound).map_err(io::Error::other)?;
        let mut written = 0;
        // SAFETY: disjoint buffers, with bound writable bytes and a valid size slot.
        let hr = unsafe { (methods.compress)(this, bytes.as_ptr(), bytes.len(), level, out.as_mut_ptr(), bound, &mut written) };
        if hr.is_err() || written == 0 || written > bound {
            return Err(io::Error::other("GDeflate compression failed"));
        }
        // SAFETY: on success the codec initialized exactly this prefix.
        unsafe { out.set_len(written) };
        Ok(out)
    }

    /// Fills `out` from a stream of [`Self::compress`]. (The decoder trusts what it gets.)
    #[cfg(test)]
    pub(super) fn unpack_to(&mut self, stream: &[u8], out: &mut [u8]) -> bool {
        let mut written = 0;
        // SAFETY: a live codec used by this thread alone, and two slices that do not overlap.
        let hr = unsafe { (self.methods().decompress)(self.object.as_raw(), stream.as_ptr(), stream.len(), out.as_mut_ptr(), out.len(), &mut written) };
        hr.is_ok() && written == out.len()
    }
}

/// Synchronous setup probe, including factory creation. Pass the absolute
/// directory of the trusted DirectStorage installation. No PATH or CWD search.
pub fn available(dir: &Path) -> bool {
    enabled() && Encoder::open(Format::asked(), dir).is_some()
}

/// A single complete mip of one array slice (all depth slices for a volume).
#[derive(Clone, Copy)]
pub struct Tiled {
    /// Title resource description, as in files_tiles::layout.
    pub desc: [u32; 14],
    pub mip: u32,
    pub slice: u32,
    /// Start of this read in the tiled image. Only complete pieces are accepted.
    pub offset: u64,
}

#[derive(Clone)]
pub struct Job {
    /// Cache identity including source version and destination layout.
    pub key: [u8; 32],
    /// Already inflated, BCPack decoded where applicable.
    pub bytes: Arc<[u8]>,
    /// None for archive pieces or already prepared PC footprints.
    pub tiled: Option<Tiled>,
}

pub struct Payload {
    pub key: [u8; 32],
    pub uncompressed_size: u32,
    pub stream: Vec<u8>,
}

const OFFLINE_MAX: usize = 256 << 20;
// Stay below Layout::detile's 8 MiB helper-pool threshold in play.
const LIVE_MAX: usize = (8 << 20) - 1;
const QUEUE: usize = 4;
const LIVE_SOURCE: usize = 16 << 20;

fn pc_bytes(job: &Job, max: usize) -> io::Result<Cow<'_, [u8]>> {
    let invalid = || io::Error::new(ErrorKind::InvalidInput, "invalid or oversized cache unit");
    let Some(t) = job.tiled else {
        if job.bytes.is_empty() || job.bytes.len() > max {
            return Err(invalid());
        }
        return Ok(Cow::Borrowed(&job.bytes));
    };
    // files_tiles selects plane zero. Never silently drop a stencil plane.
    if larp_formats::texture::format(t.desc[8]).is_some_and(|f| f.stencil) {
        return Err(invalid());
    }
    let image = files_tiles::layout(&t.desc).ok_or_else(invalid)?;
    if t.mip >= image.desc.mips || t.slice >= files_tiles::slices(&image) {
        return Err(invalid());
    }
    let end = t.offset.checked_add(job.bytes.len() as u64).ok_or_else(invalid)?;
    if t.offset != 0 || end < image.size {
        let (from, to) = files_tiles::place(&image, t.mip, t.slice);
        if image.thick || files_tiles::volume(&image) || from < t.offset || to > end {
            return Err(invalid());
        }
    }
    // One placed footprint at offset zero. Pad BC block rows and raw pixel
    // rows identically, including the last row of each depth slice.
    let rows = files_tiles::Rows::of(&image, t.mip, 256);
    if rows.bytes() > max as u64 {
        return Err(invalid());
    }
    let mut out = Vec::new();
    out.try_reserve_exact(rows.bytes() as usize).map_err(io::Error::other)?;
    out.resize(rows.bytes() as usize, 0);
    let read = files_tiles::Read { bytes: &job.bytes, offset: t.offset, image: &image, shift: 0 };
    if read.lay(&[(t.mip, t.slice)], &[(0, rows)], &mut out) != [true] {
        return Err(invalid());
    }
    Ok(Cow::Owned(out))
}

fn encode(
    job: &Job,
    max: usize,
    interrupted: impl Fn() -> bool,
    compress: &mut impl FnMut(&[u8]) -> io::Result<Vec<u8>>,
) -> io::Result<Option<Payload>> {
    if interrupted() {
        return Ok(None);
    }
    let bytes = pc_bytes(job, max)?;
    if interrupted() {
        return Ok(None);
    }
    let stream = compress(&bytes)?;
    Ok((!interrupted()).then_some(Payload { key: job.key, uncompressed_size: bytes.len() as u32, stream }))
}

static ACTIVE: AtomicBool = AtomicBool::new(false);

struct Worker;

impl Drop for Worker {
    fn drop(&mut self) {
        ACTIVE.store(false, Release);
    }
}

#[derive(Default)]
struct Control {
    stop: AtomicBool,
    ready: AtomicBool,
}

/// One optional, process-wide live producer. Share this handle by reference
/// or Arc. Shutdown never waits for a codec call, disk I/O or a thread join.
pub struct Live {
    control: Arc<Control>,
    sender: mpsc::SyncSender<Job>,
    worker: thread::JoinHandle<()>,
}

impl Live {
    /// Start once at setup. The worker loads its own codec and calls store
    /// on that same thread. Failed setup leaves try_submit returning false.
    pub fn start(dir: PathBuf, store: impl FnMut(Payload) + Send + 'static) -> Option<Self> {
        if !enabled() {
            return None;
        }
        Self::spawn(move |rx, control| {
            if let Some(mut codec) = Encoder::open(Format::asked(), &dir) {
                run(
                    rx,
                    control,
                    || !limit::ordinary_has(64 << 20) || super::card_memory_pressure().1,
                    |bytes| codec.compress(bytes, -1),
                    store,
                );
            }
        })
    }

    fn spawn(work: impl FnOnce(mpsc::Receiver<Job>, &Control) + Send + 'static) -> Option<Self> {
        if ACTIVE.swap(true, AcqRel) {
            return None;
        }
        let guard = Worker;
        let (sender, rx) = mpsc::sync_channel(QUEUE);
        let control = Arc::new(Control::default());
        let shared = control.clone();
        let worker = thread::Builder::new()
            .name("pc-gdeflate".into())
            .spawn(move || {
                let _guard = guard;
                // SAFETY: set priority only for this thread, before any codec work.
                if unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) } != 0 && !shared.stop.load(Acquire) {
                    work(rx, &shared);
                }
            })
            .ok()?;
        Some(Self { control, sender, worker })
    }

    /// True after shutdown or worker exit, including failed DLL/priority setup.
    pub fn stopped(&self) -> bool {
        self.control.stop.load(Acquire) || self.worker.is_finished()
    }

    /// Bounded speculative admission. Never copies source bytes or waits for
    /// a slot. Returns false during startup, pressure or shutdown. Admission
    /// does not guarantee publication. Larger units belong in preconvert.
    pub fn try_submit(&self, job: &Job) -> bool {
        !self.stopped()
            && self.control.ready.load(Acquire)
            && !super::card_memory_pressure().1
            && !job.bytes.is_empty()
            && job.bytes.len() <= LIVE_SOURCE
            && (job.tiled.is_some() || job.bytes.len() <= LIVE_MAX)
            && self.sender.try_send(job.clone()).is_ok()
    }

    pub fn shutdown(&self) {
        self.control.stop.store(true, Release);
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run(
    rx: mpsc::Receiver<Job>,
    control: &Control,
    pressure: impl Fn() -> bool,
    mut compress: impl FnMut(&[u8]) -> io::Result<Vec<u8>>,
    mut store: impl FnMut(Payload),
) {
    const POLL: Duration = Duration::from_millis(25);
    let stopped = || control.stop.load(Acquire);
    let interrupted = || stopped() || pressure();
    while !stopped() {
        if pressure() {
            // Release speculative source references instead of pinning them
            // throughout a shortage. No catch-up burst on recovery.
            control.ready.store(false, Release);
            while rx.try_recv().is_ok() {}
            thread::sleep(POLL);
            continue;
        }
        control.ready.store(true, Release);
        let job = match rx.recv_timeout(POLL) {
            Ok(job) => job,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        // Neither detile nor CompressBuffer is interruptible. Recheck on
        // each side so a pressure/stop signal suppresses the next stage.
        if let Ok(Some(payload)) = encode(&job, LIVE_MAX, interrupted, &mut compress) {
            store(payload);
        }
    }
}

/// Full Pre-Convert. Run on an offline thread. Supply a stable ordered
/// iterator of deferred reads and a generation covering that order, source
/// revisions, conversion version and cache generation. The caller exclusively
/// owns the checkpoint path and the sibling with ".tmp" appended.
///
/// The store must commit durably and tolerate a repeated key after a crash.
/// Progress reports (committed, total) at resume and after each checkpoint.
/// Returns the committed count, less than total on cancellation.
pub fn preconvert<F: FnOnce() -> io::Result<Job>>(
    dir: &Path,
    checkpoint: &Path,
    generation: [u8; 32],
    jobs: impl ExactSizeIterator<Item = F>,
    cancel: &AtomicBool,
    store: impl FnMut(Payload) -> io::Result<()>,
    progress: impl FnMut(usize, usize),
) -> io::Result<usize> {
    if !enabled() {
        return Err(ErrorKind::Unsupported.into());
    }
    let mut codec = Encoder::open(Format::asked(), dir).ok_or(ErrorKind::Unsupported)?;
    convert(checkpoint, generation, jobs, cancel, store, progress, |bytes| codec.compress(bytes, 1))
}

fn convert<F: FnOnce() -> io::Result<Job>>(
    checkpoint: &Path,
    generation: [u8; 32],
    jobs: impl ExactSizeIterator<Item = F>,
    cancel: &AtomicBool,
    mut store: impl FnMut(Payload) -> io::Result<()>,
    mut progress: impl FnMut(usize, usize),
    mut compress: impl FnMut(&[u8]) -> io::Result<Vec<u8>>,
) -> io::Result<usize> {
    let total = jobs.len();
    let mut done = resume(checkpoint, generation, total)?;
    progress(done, total);
    let cancelled = || cancel.load(Acquire);
    let mut pending = jobs.skip(done);
    while !cancelled() {
        let Some(load) = pending.next() else { break };
        let Some(payload) = encode(&load()?, OFFLINE_MAX, cancelled, &mut compress)? else { break };
        store(payload)?;
        done += 1;
        save(checkpoint, &record(generation, total, done))?;
        progress(done, total);
    }
    Ok(done)
}

// Fixed, versioned record. A stale or torn checkpoint can only cause replay.
fn record(generation: [u8; 32], total: usize, done: usize) -> [u8; 88] {
    let mut bytes = [0; 88];
    bytes[..8].copy_from_slice(b"PCGDF001");
    bytes[8..40].copy_from_slice(&generation);
    bytes[40..48].copy_from_slice(&(total as u64).to_le_bytes());
    bytes[48..56].copy_from_slice(&(done as u64).to_le_bytes());
    let hash = blake3::hash(&bytes[..56]);
    bytes[56..].copy_from_slice(hash.as_bytes());
    bytes
}

fn resume(path: &Path, generation: [u8; 32], total: usize) -> io::Result<usize> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut bytes = [0; 88];
    if file.metadata()?.len() != bytes.len() as u64 {
        return Ok(0);
    }
    file.read_exact(&mut bytes)?;
    let mut count = [0; 8];
    count.copy_from_slice(&bytes[48..56]);
    let done = u64::from_le_bytes(count) as usize;
    Ok(if done <= total && bytes == record(generation, total, done) { done } else { 0 })
}

fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let write = || {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// A stream of [`Codec::compress`] unpacked again.
#[cfg(test)]
pub(super) fn unpacked(dir: &Path, stream: &[u8], raw: usize) -> Vec<u8> {
    let codec = Codec::open(dir).unwrap();
    let (mut out, mut written) = (vec![0; raw], 0);
    // SAFETY: a live codec used by this thread alone, and room for what the stream was made from.
    let hr = unsafe {
        (codec.methods().decompress)(codec.object.as_raw(), stream.as_ptr(), stream.len(), out.as_mut_ptr(), raw, &mut written)
    };
    assert!(hr.is_ok() && written == raw);
    out
}

#[cfg(test)]
mod tests {
    use super::files_tiles::tests::{described, painted};
    use super::*;
    use std::time::Instant;
    use windows_sys::Win32::System::Threading::GetThreadPriority;

    fn piece(n: u8) -> Job {
        Job { key: [n; 32], bytes: Arc::from([n; 100]), tiled: None }
    }

    // Only feed the CPU decoder complete streams just produced by the DLL.
    fn decode(codec: &mut Codec, payload: &Payload) -> Vec<u8> {
        let mut out = vec![0; payload.uncompressed_size as usize];
        let mut written = 0;
        // SAFETY: trusted fresh stream and its original destination size.
        let hr = unsafe {
            (codec.methods().decompress)(
                codec.object.as_raw(),
                payload.stream.as_ptr(),
                payload.stream.len(),
                out.as_mut_ptr(),
                out.len(),
                &mut written,
            )
        };
        assert!(hr.is_ok());
        assert_eq!(written, out.len());
        out
    }

    fn round_trip(mut check: impl FnMut(&Job, &[u8])) {
        for desc in [
            described(3, 512, 512, 1, 10, 98), // BC7
            described(3, 260, 132, 2, 8, 71),  // BC1, array
            described(3, 61, 35, 1, 4, 28),    // RGBA8
            described(4, 32, 16, 8, 4, 28),    // volume
        ] {
            let image = files_tiles::layout(&desc).unwrap();
            let (source, expected) = painted(&image, 7);
            let bytes: Arc<[u8]> = source.into();
            for ((mip, slice), tight) in expected {
                let rows = files_tiles::Rows::of(&image, mip, 1);
                let mut pc = Vec::new();
                for row in tight.chunks_exact(rows.row as usize) {
                    pc.extend_from_slice(row);
                    pc.resize(pc.len().next_multiple_of(256), 0);
                }
                let tiled = Tiled { desc, mip, slice, offset: 0 };
                let job = Job { key: [mip as u8; 32], bytes: bytes.clone(), tiled: Some(tiled) };
                check(&job, &pc);
                if slice == 1 && mip == 0 {
                    let (offset, end) = files_tiles::place(&image, mip, slice);
                    let part =
                        Job { bytes: Arc::from(&bytes[offset as usize..end as usize]), tiled: Some(Tiled { offset, ..tiled }), ..job };
                    check(&part, &pc);
                }
            }
        }
        check(&piece(23), &[23; 100]);
    }

    #[test]
    fn bc_raw_and_partial_reads_match_padded_pc_footprints() {
        round_trip(|job, expected| assert_eq!(&*pc_bytes(job, LIVE_MAX).unwrap(), expected));
    }

    #[test]
    fn directstorage_round_trip() {
        // CI without the optional runtime still runs the footprint and
        // scheduling tests. An explicitly selected runtime must work.
        let dir = std::env::var_os("LARP_TEST_DSTORAGE_DIR").map(PathBuf::from);
        let exe = std::env::current_exe().unwrap();
        let path = dir.as_deref().unwrap_or_else(|| exe.parent().unwrap());
        let Some(mut codec) = Codec::open(path) else {
            assert!(dir.is_none(), "could not open the specified test DirectStorage installation");
            eprintln!("DirectStorage absent. Set LARP_TEST_DSTORAGE_DIR for codec tests.");
            return;
        };
        assert_eq!(available(path), enabled());
        round_trip(|job, expected| {
            for level in [-1, 1] {
                let payload = encode(job, OFFLINE_MAX, || false, &mut |b| codec.compress(b, level)).unwrap().unwrap();
                assert_eq!(payload.key, job.key);
                assert_eq!(decode(&mut codec, &payload), expected);
            }
        });
        let checkpoint = Checkpoint::new("full");
        let converted = preconvert(
            path,
            &checkpoint.0,
            [2; 32],
            (0..2).map(|n| move || Ok(piece(n))),
            &AtomicBool::new(false),
            |p| {
                assert_eq!(decode(&mut codec, &p), [p.key[0]; 100]);
                Ok(())
            },
            |_, _| {},
        );
        if enabled() {
            assert_eq!(converted.unwrap(), 2);
            assert_eq!(resume(&checkpoint.0, [2; 32], 2).unwrap(), 2);
        } else {
            assert_eq!(converted.unwrap_err().kind(), ErrorKind::Unsupported);
            assert!(!checkpoint.0.exists());
        }
    }

    #[test]
    fn missing_or_relative_dll_directory_disables_codec() {
        assert!(Codec::open(Path::new(".")).is_none());
        let absent = std::env::current_exe().unwrap().join("missing-runtime");
        assert!(Codec::open(&absent).is_none());
        assert!(!available(&absent));
        let result = preconvert(
            &absent,
            &absent,
            [0; 32],
            (0..1).map(|_| || panic!("read without a codec")),
            &AtomicBool::new(false),
            |_| panic!("stored without a codec"),
            |_, _| panic!("progress without a codec"),
        );
        assert_eq!(result.unwrap_err().kind(), ErrorKind::Unsupported);
    }

    #[test]
    fn invalid_units_never_enter_the_codec() {
        let desc = described(3, 512, 512, 1, 10, 98);
        let t = Tiled { desc, mip: 0, slice: 0, offset: 0 };
        for tiled in [t, Tiled { mip: 10, ..t }, Tiled { slice: 1, ..t }, Tiled { offset: u64::MAX, ..t }] {
            let job = Job { tiled: Some(tiled), ..piece(0) };
            assert!(encode(&job, LIVE_MAX, || false, &mut |_| panic!("invalid unit")).is_err());
        }
        assert!(pc_bytes(&piece(0), 99).is_err());
        assert!(pc_bytes(&Job { bytes: Arc::from([]), ..piece(0) }, LIVE_MAX).is_err());
        let t = Tiled { desc: described(3, 2048, 1024, 1, 1, 28), ..t };
        let big = Job { bytes: vec![0; 8 << 20].into(), tiled: Some(t), ..piece(1) };
        assert!(pc_bytes(&big, LIVE_MAX).is_err());
    }

    struct Checkpoint(PathBuf);
    impl Checkpoint {
        fn new(name: &str) -> Self {
            Self(std::env::temp_dir().join(format!("tequila-gdeflate-{}-{name}", std::process::id())))
        }
    }
    impl Drop for Checkpoint {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    #[test]
    fn cancellation_resumes_without_loading_committed_inputs() -> io::Result<()> {
        let checkpoint = Checkpoint::new("resume");
        let path = &checkpoint.0;
        let flag = AtomicBool::new(false);
        let mut committed = Vec::new();
        let mut progress = Vec::new();
        let mut store = |p: Payload| {
            committed.push(p.key[0]);
            Ok(())
        };
        let done = convert(
            path,
            [9; 32],
            (0..4).map(|n| move || Ok(piece(n))),
            &flag,
            &mut store,
            |n, total| {
                progress.push((n, total));
                if n == 2 {
                    flag.store(true, Release);
                }
            },
            |b| Ok(b.to_vec()),
        )?;
        assert_eq!(done, 2);
        assert_eq!(progress, [(0, 4), (1, 4), (2, 4)]);
        assert_eq!(resume(path, [9; 32], 4)?, 2);
        assert_eq!(resume(path, [9; 32], 5)?, 0);
        assert_eq!(resume(path, [8; 32], 4)?, 0);
        flag.store(false, Release);
        let jobs = (0..4).map(|n| {
            move || {
                assert!(n >= 2);
                Ok(piece(n))
            }
        });
        let done = convert(path, [9; 32], jobs, &flag, store, |n, total| progress.push((n, total)), |b| Ok(b.to_vec()))?;
        assert_eq!(done, 4);
        assert_eq!(committed, [0, 1, 2, 3]);
        assert_eq!(&progress[3..], [(2, 4), (3, 4), (4, 4)]);
        let mut torn = record([9; 32], 4, 4);
        torn[48] = 3;
        fs::write(path, torn)?;
        assert_eq!(resume(path, [9; 32], 4)?, 0);
        fs::write(path, b"truncated")?;
        assert_eq!(resume(path, [9; 32], 4)?, 0);
        Ok(())
    }

    #[test]
    fn failed_write_and_mid_encode_cancel_keep_previous_checkpoint() -> io::Result<()> {
        let checkpoint = Checkpoint::new("write");
        let path = &checkpoint.0;
        let flag = AtomicBool::new(false);
        let jobs = || (0..3).map(|n| move || Ok(piece(n)));
        let result = convert(
            path,
            [1; 32],
            jobs(),
            &flag,
            |p| {
                if p.key[0] == 1 {
                    return Err(io::Error::other("disk full"));
                }
                Ok(())
            },
            |_, _| {},
            |b| Ok(b.to_vec()),
        );
        assert!(result.is_err());
        assert_eq!(resume(path, [1; 32], 3)?, 1);
        let done = convert(
            path,
            [1; 32],
            jobs(),
            &flag,
            |_| panic!("cancelled"),
            |_, _| {},
            |b| {
                flag.store(true, Release);
                Ok(b.to_vec())
            },
        )?;
        assert_eq!(done, 1);
        assert_eq!(resume(path, [1; 32], 3)?, 1);
        Ok(())
    }

    const WAIT: Duration = Duration::from_secs(5);
    fn until(condition: impl Fn() -> bool) {
        let start = Instant::now();
        while !condition() {
            assert!(start.elapsed() < WAIT);
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn one_below_normal_worker_bounded_pressure_and_shutdown() {
        let pressure = Arc::new(AtomicBool::new(false));
        let low = pressure.clone();
        let (began, entered) = mpsc::channel();
        let (release, wait) = mpsc::channel();
        let (stored, results) = mpsc::channel();
        let live = Live::spawn(move |rx, control| {
            run(
                rx,
                control,
                || low.load(Acquire),
                |bytes| {
                    // SAFETY: querying this thread's own priority.
                    let priority = unsafe { GetThreadPriority(GetCurrentThread()) };
                    began.send((bytes[0], priority)).unwrap();
                    wait.recv_timeout(WAIT).unwrap();
                    Ok(bytes.to_vec())
                },
                |p| stored.send(p.key[0]).unwrap(),
            );
        })
        .unwrap();
        until(|| live.control.ready.load(Acquire));
        assert!(Live::spawn(|_, _| {}).is_none());
        assert!(live.try_submit(&piece(1)));
        assert_eq!(entered.recv_timeout(WAIT).unwrap(), (1, THREAD_PRIORITY_BELOW_NORMAL));
        let pending = piece(2);
        for _ in 0..QUEUE {
            assert!(live.try_submit(&pending));
        }
        assert!(!live.try_submit(&piece(3)));
        pressure.store(true, Release);
        release.send(()).unwrap();
        until(|| !live.control.ready.load(Acquire) && Arc::strong_count(&pending.bytes) == 1);
        assert!(!live.try_submit(&piece(4)));
        pressure.store(false, Release);
        until(|| live.control.ready.load(Acquire));
        assert!(live.try_submit(&piece(5)));
        assert_eq!(entered.recv_timeout(WAIT).unwrap().0, 5);
        release.send(()).unwrap();
        assert_eq!(results.recv_timeout(WAIT).unwrap(), 5);
        assert!(live.try_submit(&piece(6)));
        assert_eq!(entered.recv_timeout(WAIT).unwrap().0, 6);
        assert!(live.try_submit(&piece(7)));
        live.shutdown();
        assert!(!live.try_submit(&piece(8)));
        release.send(()).unwrap();
        until(|| live.worker.is_finished());
        assert!(results.try_recv().is_err());
        assert!(entered.try_recv().is_err());
        assert!(!ACTIVE.load(Acquire));

        // A failed asynchronous probe must not leave the singleton reserved.
        let absent = std::env::current_exe().unwrap().join("missing-runtime");
        let failed = Live::start(absent, |_| panic!("stored without a codec"));
        if enabled() {
            let failed = failed.unwrap();
            until(|| failed.stopped());
            assert!(!failed.try_submit(&piece(9)));
            assert!(!ACTIVE.load(Acquire));
        } else {
            assert!(failed.is_none());
        }
    }
}
