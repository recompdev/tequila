//! No gap on the screen where the engine's frame comes late while Streamline makes DLSS's pictures: at a camera cut above all.
//!
//! With them the screen gets a picture on every beat, at 40 frames a second and 3x one every 8.3 ms. At a cut three things break the beat, and a screen
//! with variable refresh shows each as a flash (at the cuts of a cutscene 22 to 26 ms were measured in place of 8.3):
//!
//! 1. For a frame that says `reset` nothing is generated, and the library looks for cuts by itself too (DLSS-G's guide, 20). A cut within a world that
//!    goes on is not told, and the camera's axes of that one frame are given at half length, with which the library's own search rests ([`bridge`]).
//! 2. The first frame of a shot takes the card 12 to 18 ms longer. Streamline's queue stands and waits for the engine's until then. Its thread waits here
//!    instead, and where the next beat comes first the last picture is copied into the window's next buffer and shown once more ([`gate`]). The queue
//!    would only have stood: this costs neither frames nor delay.
//! 3. The driver is told how far apart a frame's pictures are to be shown, and is given the time a frame took three frames ago. After a long one the
//!    pictures three frames later come 14 ms apart. It gets the middle one of the last nine ([`Spacing`]).
//!
//! What is behind another program's hook is left alone: two that catch each other's calls go round for ever (Steam's overlay has `Present`). So only
//! functions that are still Windows' own are caught, and none of those that overlays want.
//!
//! * `LARP_PC_FG_FILL_GAPS=1`: all of this. Without it there is nothing of it, on an RTX 50 neither: a player's 5070 Ti at 3x had a frame of 50 to 60 ms
//!   about every second with it. It was made for an RTX 50, which spaces the pictures itself.
use std::cell::Cell;
use std::ffi::{CStr, c_void};
use std::path::Path;
use std::sync::atomic::{
    AtomicBool, AtomicU32, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_QUEUE_DESC, D3D12_FENCE_FLAG_NONE, D3D12_RESOURCE_BARRIER, D3D12_RESOURCE_BARRIER_0, D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
    D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_PRESENT,
    D3D12_RESOURCE_STATES, D3D12_RESOURCE_TRANSITION_BARRIER, ID3D12CommandAllocator, ID3D12CommandQueue, ID3D12CommandQueue_Vtbl, ID3D12Device,
    ID3D12Fence, ID3D12GraphicsCommandList, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
    IDXGIFactory2, IDXGISwapChain3, IDXGISwapChain3_Vtbl,
};
use windows::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{HRESULT, Interface};
use windows_sys::Win32::Foundation::{FARPROC, HMODULE};

use super::streamline::Constants;

/// So much later than its beat a frame may come before the last picture is shown once more.
const GRACE: Duration = Duration::from_millis(3);
/// A frame of the engine's that lasts as long as this belongs to a world that goes on.
const GOES_ON: Duration = Duration::from_millis(60);
/// So many frames with pictures have to come one behind the other before a gap is filled.
const STEADY: u32 = 40;

// ---- Whether --------------------------------------------------------------------------------------------------------------------------------

fn wanted(said: Option<&str>) -> bool {
    matches!(said.map(str::trim), Some("1" | "on" | "true" | "yes"))
}

fn asked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| wanted(std::env::var("LARP_PC_FG_FILL_GAPS").ok().as_deref()))
}

/// Set once everything stands, and off again for good where something fails.
static ON: AtomicBool = AtomicBool::new(false);

// ---- 1: a cut -------------------------------------------------------------------------------------------------------------------------------

/// What is told of a frame in place of `constants`, if it is the first of a new shot in a world that goes on.
pub(super) fn bridge(constants: &Constants) -> Option<Constants> {
    static BEFORE: Mutex<Option<Instant>> = Mutex::new(None);
    if !ON.load(Relaxed) {
        return None;
    }
    let now = Instant::now();
    let before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner).replace(now);
    before.is_some_and(|before| now.saturating_duration_since(before) < GOES_ON).then(|| constants.over_a_cut()).flatten()
}

// ---- 3: how far apart -----------------------------------------------------------------------------------------------------------------------

/// The middle one of the last values: single long frames count for nothing, and a lasting change of the frame rate is followed five frames later.
struct Spacing {
    last: [f32; 9],
    n: usize,
    at: usize,
    before: Option<Instant>,
}

impl Spacing {
    const RESTED: Duration = Duration::from_millis(250);

    const fn new() -> Self {
        Self { last: [0.0; 9], n: 0, at: 0, before: None }
    }

    fn middle(&mut self, ms: f32, now: Instant) -> f32 {
        if self.before.replace(now).is_none_or(|before| now.saturating_duration_since(before) > Self::RESTED) {
            (self.n, self.at) = (0, 0);
        }
        self.last[self.at] = ms;
        self.at = (self.at + 1) % self.last.len();
        self.n = (self.n + 1).min(self.last.len());
        if self.n < 5 {
            return ms;
        }
        let mut sorted = self.last;
        let sorted = &mut sorted[..self.n];
        sorted.sort_unstable_by(f32::total_cmp);
        sorted[self.n / 2]
    }
}

/// What the driver is told of a frame's pictures, by what Streamline hands it (not in NVAPI's headers).
#[repr(C)]
#[derive(Clone, Copy)]
struct Flips {
    version: u32,
    shown: u32,
    reserved: u32,
    count: u32,
    frame_ms: f32,
    other_ms: f32,
}

const FLIPS: u32 = 0xF314_8C42;

type Query = unsafe extern "C" fn(u32) -> *const c_void;
type SetFlips = unsafe extern "C" fn(*mut c_void, u32, *const Flips, *mut c_void) -> i32;
static QUERY: AtomicUsize = AtomicUsize::new(0);
static SET_FLIPS: AtomicUsize = AtomicUsize::new(0);
static LOOKUP: AtomicUsize = AtomicUsize::new(0);

/// In place of `GetProcAddress` for Streamline's plugin of DLSS-G alone.
unsafe extern "system" fn lookup(module: HMODULE, name: *const u8) -> FARPROC {
    // SAFETY: the plugin's own way to it, in place before this is; the plugin's arguments.
    let found = unsafe { std::mem::transmute::<usize, super::streamline::GetProcAddressFn>(LOOKUP.load(Acquire))(module, name) };
    // (A number stands in the lowest 16 bits, and is no name.)
    // SAFETY: else a text with an end.
    if found.is_none() || (name as usize) < 0x1_0000 || unsafe { CStr::from_ptr(name.cast()) } != c"nvapi_QueryInterface" {
        return found;
    }
    QUERY.store(found.map_or(0, |f| f as usize), Release);
    // SAFETY: what is asked for has this form.
    Some(unsafe { std::mem::transmute::<Query, unsafe extern "system" fn() -> isize>(query) })
}

unsafe extern "C" fn query(id: u32) -> *const c_void {
    // SAFETY: the driver's function, found above.
    let found = unsafe { std::mem::transmute::<usize, Query>(QUERY.load(Acquire))(id) };
    if id != FLIPS || found.is_null() {
        return found;
    }
    SET_FLIPS.store(found as usize, Release);
    set_flips as *const c_void
}

unsafe extern "C" fn set_flips(device: *mut c_void, of: u32, flips: *const Flips, more: *mut c_void) -> i32 {
    static SPACING: Mutex<Spacing> = Mutex::new(Spacing::new());
    // SAFETY: the driver's function, found above.
    let was = unsafe { std::mem::transmute::<usize, SetFlips>(SET_FLIPS.load(Acquire)) };
    // SAFETY: the version stands first, and says how long it is.
    if ON.load(Relaxed) && !flips.is_null() && unsafe { (*flips).version } & 0xffff == size_of::<Flips>() as u32 {
        // SAFETY: as above.
        let mut own = unsafe { *flips };
        if (2..=6).contains(&own.count) && (5.0..100.0).contains(&own.frame_ms) {
            let now = Instant::now();
            shows(own.count, now);
            own.frame_ms = SPACING.lock().unwrap_or_else(PoisonError::into_inner).middle(own.frame_ms, now);
            // SAFETY: the caller's arguments, but for the time in a copy.
            return unsafe { was(device, of, &own, more) };
        }
    }
    // SAFETY: the caller's arguments.
    unsafe { was(device, of, flips, more) }
}

// ---- 2: a late frame ------------------------------------------------------------------------------------------------------------------------

/// How long the engine's frames take, and when the card finished the last.
#[derive(Clone, Copy)]
struct Beat {
    finished: Option<Instant>,
    ms: f64,
    value: u64,
}

impl Beat {
    const fn new() -> Self {
        Self { finished: None, ms: 0.0, value: 0 }
    }

    /// The frame of this `value` of the fence is finished.
    fn finishes(&mut self, value: u64, now: Instant) {
        if let Some(before) = self.finished.replace(now) {
            let took = now.saturating_duration_since(before).as_secs_f64() * 1000.0;
            if took > 8.0 && took < 60.0 {
                self.ms = if self.ms == 0.0 { took } else { self.ms + ((took - self.ms) * 0.1).clamp(-0.5, 0.5) };
            }
        }
        self.value = value;
    }

    /// When the next one is to be there, and how long one is. None: they are too short to leave a gap, or too long to be a beat.
    fn next(&self) -> Option<(Instant, Duration)> {
        let one = Duration::from_secs_f64(self.ms / 1000.0);
        (12.0..=45.0).contains(&self.ms).then_some(())?;
        Some((self.finished? + one, one))
    }
}

/// Frames that came with pictures, one behind the other.
struct Run {
    pictures: u32,
    told: Option<Instant>,
    steady: u32,
}

impl Run {
    const fn new() -> Self {
        Self { pictures: 0, told: None, steady: 0 }
    }

    /// The frame before had so many pictures, and the beat goes on.
    fn takes(&mut self, now: Instant, window: bool) -> Option<u32> {
        let pictures = std::mem::take(&mut self.pictures);
        let lately = self.told.is_some_and(|told| now.saturating_duration_since(told) < GOES_ON);
        self.steady = if window && lately && (2..=6).contains(&pictures) { self.steady.saturating_add(1) } else { 0 };
        (self.steady >= STEADY).then_some(pictures)
    }
}

thread_local! {
    /// Between the two marks of the engine's present, on its thread.
    static PRESENTS: Cell<bool> = const { Cell::new(false) };
    /// This is Streamline's thread, which shows the pictures.
    static SHOWS: Cell<bool> = const { Cell::new(false) };
}

/// The fence Streamline's queue waits for, and the value of the engine's last present.
static ENGINE: Mutex<Option<(ID3D12Fence, u64)>> = Mutex::new(None);
static ENGINE_IS: AtomicUsize = AtomicUsize::new(0);
static PRESENTED: Condvar = Condvar::new();
static BEAT: Mutex<Beat> = Mutex::new(Beat::new());
static RUN: Mutex<Run> = Mutex::new(Run::new());
/// The window's chain as Streamline's thread asked it last: it asks before each frame.
static CHAIN: AtomicUsize = AtomicUsize::new(0);
static FILLED: AtomicU32 = AtomicU32::new(0);

type OnQueue = unsafe extern "system" fn(*mut c_void, *mut c_void, u64) -> HRESULT;
type Index = unsafe extern "system" fn(*mut c_void) -> u32;
static SIGNAL: AtomicUsize = AtomicUsize::new(0);
static WAIT: AtomicUsize = AtomicUsize::new(0);
static INDEX: AtomicUsize = AtomicUsize::new(0);

fn on_queue(function: &AtomicUsize) -> OnQueue {
    // SAFETY: Windows' own function of this form, there before ours is in its place.
    unsafe { std::mem::transmute::<usize, OnQueue>(function.load(Acquire)) }
}

/// The engine's own present begins (4) or is over (5): of the marks for Reflex.
pub(super) fn marks(kind: u32) {
    if matches!(kind, 4 | 5) && ON.load(Relaxed) {
        PRESENTS.set(kind == 4);
    }
}

/// Streamline's thread tells the driver of a frame's pictures.
fn shows(pictures: u32, now: Instant) {
    SHOWS.set(true);
    let mut run = RUN.lock().unwrap_or_else(PoisonError::into_inner);
    (run.pictures, run.told) = (pictures, Some(now));
}

unsafe extern "system" fn index(chain: *mut c_void) -> u32 {
    if SHOWS.get() {
        CHAIN.store(chain as usize, Relaxed);
    }
    // SAFETY: Windows' own function, with the caller's chain.
    unsafe { std::mem::transmute::<usize, Index>(INDEX.load(Acquire))(chain) }
}

unsafe extern "system" fn signal(queue: *mut c_void, fence: *mut c_void, value: u64) -> HRESULT {
    // SAFETY: the caller's arguments.
    let said = unsafe { on_queue(&SIGNAL)(queue, fence, value) };
    // (The first behind the mark is what Streamline's queue waits for.)
    if PRESENTS.replace(false)
        && said.is_ok()
        // SAFETY: the caller's live fence.
        && let Some(fence) = unsafe { ID3D12Fence::from_raw_borrowed(&fence) }
    {
        let mut engine = ENGINE.lock().unwrap_or_else(PoisonError::into_inner);
        if ENGINE_IS.swap(fence.as_raw() as usize, Relaxed) != fence.as_raw() as usize {
            *BEAT.lock().unwrap_or_else(PoisonError::into_inner) = Beat::new();
        }
        *engine = Some((fence.clone(), value));
        PRESENTED.notify_one();
    }
    said
}

unsafe extern "system" fn wait(queue: *mut c_void, fence: *mut c_void, value: u64) -> HRESULT {
    static LAST: AtomicU64 = AtomicU64::new(0);
    if fence as usize == ENGINE_IS.load(Relaxed)
        && ON.load(Relaxed)
        && SHOWS.get()
        && LAST.swap(value, Relaxed) != value
        // SAFETY: the caller's live queue and fence.
        && let Some((queue, fence)) = unsafe { ID3D12CommandQueue::from_raw_borrowed(&queue).zip(ID3D12Fence::from_raw_borrowed(&fence)) }
    {
        gate(queue, fence, value);
    }
    // SAFETY: the caller's arguments.
    unsafe { on_queue(&WAIT)(queue, fence, value) }
}

/// An event of Windows', for one thread.
struct Event(HANDLE);

// SAFETY: a handle of the whole program's.
unsafe impl Send for Event {}

impl Event {
    fn new() -> windows::core::Result<Self> {
        // SAFETY: no name, and nothing it points to.
        unsafe { CreateEventW(None, false, false, None) }.map(Self)
    }

    fn wait(&self, ms: u32) {
        // SAFETY: a live event.
        unsafe { WaitForSingleObject(self.0, ms) };
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn completed(fence: &ID3D12Fence) -> u64 {
    // SAFETY: a plain question.
    unsafe { fence.GetCompletedValue() }
}

/// On Streamline's thread, before its queue waits for the engine's frame `value`: fills the time until it is finished.
fn gate(queue: &ID3D12CommandQueue, fence: &ID3D12Fence, value: u64) {
    static FILLER: Mutex<Option<Filler>> = Mutex::new(None);
    static FAILED: AtomicU32 = AtomicU32::new(0);
    let chain = CHAIN.load(Relaxed);
    let Some(pictures) = RUN.lock().unwrap_or_else(PoisonError::into_inner).takes(Instant::now(), chain != 0) else { return };
    // The one before is to be finished first: only then does its beat count.
    let began = Instant::now();
    let beat = loop {
        let beat = *BEAT.lock().unwrap_or_else(PoisonError::into_inner);
        if beat.value + 1 >= value || began.elapsed() > Duration::from_millis(40) {
            break beat;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    let Some((next, one)) = beat.next() else { return };
    let mut shows = next + GRACE;
    let mut filler = FILLER.lock().unwrap_or_else(PoisonError::into_inner);
    // (Frame generation set up anew has another queue.)
    if filler.as_ref().is_none_or(|f| f.queue != *queue) {
        match Filler::new(queue) {
            Ok(new) => *filler = Some(new),
            Err(why) => return stop(&format!("no list to copy a picture with: {why}")),
        }
    }
    let Some(filler) = filler.as_mut() else { return };
    // SAFETY: a live fence and event.
    if unsafe { fence.SetEventOnCompletion(value, filler.event.0) }.is_err() {
        return;
    }
    // (Five more are half a beat of a frame that never comes: then it is a loading screen.)
    for _ in 0..5 {
        loop {
            if completed(fence) >= value {
                return;
            }
            let left = shows.saturating_duration_since(Instant::now());
            match left.as_micros() {
                0 => break,
                1201.. => filler.event.wait(((left.as_micros() - 200) / 1000) as u32),
                _ => std::hint::spin_loop(),
            }
        }
        // SAFETY: the chain Streamline's thread, which this is, asked for its next buffer just now.
        match unsafe { filler.again(queue, chain) } {
            Ok(true) => {
                FILLED.fetch_add(1, Relaxed);
            }
            Ok(false) => return,
            Err(why) => {
                if FAILED.fetch_add(1, Relaxed) >= 5 {
                    stop(&format!("the last picture cannot be shown again: {why}"));
                }
                return;
            }
        }
        shows = Instant::now() + one / pictures.max(1);
    }
}

/// Nothing is caught from here on.
fn stop(why: &str) {
    if ON.swap(false, Relaxed) {
        tracing::warn!("frame generation: gaps are not filled any more: {why}");
    }
}

/// What copies the picture shown last into the window's next buffer.
struct Filler {
    queue: ID3D12CommandQueue,
    fence: ID3D12Fence,
    event: Event,
    lists: Vec<(ID3D12CommandAllocator, ID3D12GraphicsCommandList, u64)>,
    count: u64,
}

fn turned(texture: &ID3D12Resource, before: D3D12_RESOURCE_STATES, after: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    let transition = D3D12_RESOURCE_TRANSITION_BARRIER {
        // SAFETY: a copy of the pointer without a reference of its own, which lives no longer than `texture` is borrowed.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
        StateBefore: before,
        StateAfter: after,
    };
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Anonymous: D3D12_RESOURCE_BARRIER_0 { Transition: std::mem::ManuallyDrop::new(transition) },
        ..Default::default()
    }
}

impl Filler {
    fn new(queue: &ID3D12CommandQueue) -> windows::core::Result<Self> {
        // SAFETY: plain calls on a live queue and its device.
        unsafe {
            let mut device: Option<ID3D12Device> = None;
            queue.GetDevice(&mut device)?;
            let device = device.ok_or_else(windows::core::Error::from_thread)?;
            let kind = queue.GetDesc().Type;
            let lists = (0..4).map(|_| {
                let room: ID3D12CommandAllocator = device.CreateCommandAllocator(kind)?;
                let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &room, None)?;
                list.Close()?;
                Ok((room, list, 0))
            });
            Ok(Self {
                queue: queue.clone(),
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                event: Event::new()?,
                lists: lists.collect::<windows::core::Result<_>>()?,
                count: 0,
            })
        }
    }

    /// Shows the picture shown last once more. `false`: there is no room for that.
    ///
    /// # Safety
    /// `chain` is the window's live `IDXGISwapChain3`, and this is the thread that presents it.
    unsafe fn again(&mut self, queue: &ID3D12CommandQueue, chain: usize) -> windows::core::Result<bool> {
        let chain = chain as *mut c_void;
        // SAFETY: the caller's.
        let Some(chain) = (unsafe { IDXGISwapChain3::from_raw_borrowed(&chain) }) else { return Ok(false) };
        let (room, list, busy) = &mut self.lists[(self.count % 4) as usize];
        // SAFETY: the buffers are in PRESENT between two presents, the card is done with this list, and all of them outlive it: they are the window's.
        unsafe {
            let buffers = chain.GetDesc1()?.BufferCount;
            if buffers < 2 || self.fence.GetCompletedValue() < *busy {
                return Ok(false);
            }
            let next = chain.GetCurrentBackBufferIndex();
            let to: ID3D12Resource = chain.GetBuffer(next)?;
            let from: ID3D12Resource = chain.GetBuffer((next + buffers - 1) % buffers)?;
            room.Reset()?;
            list.Reset(&*room, None)?;
            let (shown, reads, takes) = (D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST);
            list.ResourceBarrier(&[turned(&to, shown, takes), turned(&from, shown, reads)]);
            list.CopyResource(&to, &from);
            list.ResourceBarrier(&[turned(&to, takes, shown), turned(&from, reads, shown)]);
            list.Close()?;
            queue.ExecuteCommandLists(&[Some(list.cast()?)]);
            self.count += 1;
            *busy = self.count;
            queue.Signal(&self.fence, self.count)?;
            chain.Present(0, DXGI_PRESENT(0)).ok()?;
        }
        Ok(true)
    }
}

/// Looks on when the card finishes each of the engine's frames.
fn watch() {
    let Ok(event) = Event::new() else { return stop("no event") };
    let mut seen = (0, 0);
    let mut told = 0;
    loop {
        let (fence, value) = {
            let mut engine = ENGINE.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                match engine.as_ref() {
                    Some((fence, value)) if (fence.as_raw() as usize, *value) != seen => break (fence.clone(), *value),
                    _ => engine = PRESENTED.wait(engine).unwrap_or_else(PoisonError::into_inner),
                }
            }
        };
        seen = (fence.as_raw() as usize, value);
        // SAFETY: a live fence and event.
        if completed(&fence) < value && unsafe { fence.SetEventOnCompletion(value, event.0) }.is_ok() {
            for _ in 0..50 {
                event.wait(10);
                if completed(&fence) >= value {
                    break;
                }
            }
        }
        BEAT.lock().unwrap_or_else(PoisonError::into_inner).finishes(value, Instant::now());
        let filled = FILLED.load(Relaxed);
        if filled >= told + 100 || told == 0 && filled > 0 {
            told = filled;
            tracing::debug!("frame generation: {filled} gaps before late frames filled so far");
        }
    }
}

// ---- Setting it up --------------------------------------------------------------------------------------------------------------------------

/// Whether a function is one of Windows' own.
fn of_windows(address: usize) -> bool {
    const OWN: [&str; 5] = ["dxgi.dll", "d3d12.dll", "d3d12core.dll", "d3d12sdklayers.dll", "dxgidebug.dll"];
    super::startup_profiles::module(address)
        .and_then(|(_, path)| path.file_name().map(|name| OWN.iter().any(|own| name.eq_ignore_ascii_case(own))))
        .unwrap_or(false)
}

/// Puts `ours` into a place of a table, or of a library's own list of the functions it asks for.
///
/// # Safety
/// `place` is one, and `ours` has the form of what stands there.
unsafe fn put(place: usize, ours: usize, was: &AtomicUsize) -> windows::core::Result<()> {
    let mut before = PAGE_PROTECTION_FLAGS(0);
    // SAFETY: the caller's.
    unsafe {
        VirtualProtect(place as *const c_void, 8, PAGE_READWRITE, &mut before)?;
        was.store(*(place as *const usize), Release);
        (*(place as *const AtomicUsize)).store(ours, Release);
        VirtualProtect(place as *const c_void, 8, before, &mut before)
    }
}

/// Whether this is DLSS-G's plugin. NVIDIA's newer one, which Streamline takes in place of the one beside it, has another name, but its folder tells it:
/// `...\NGX\models\sl_dlss_g_override_0\versions\134672\files\1B0_E658700.dll`.
fn is_plugin(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("sl.dlss_g.dll"))
        || path.components().any(|part| part.as_os_str().to_string_lossy().to_ascii_lowercase().starts_with("sl_dlss_g"))
}

/// DLSS-G's plugin: where it is, and where in it the function stands with which it asks for others.
fn plugin() -> Option<(usize, u32)> {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::ProcessStatus::K32EnumProcessModules;
    use windows::Win32::System::Threading::GetCurrentProcess;
    let mut all = vec![HMODULE::default(); 2048];
    let mut bytes = 0;
    // SAFETY: room for so many bytes.
    if !unsafe { K32EnumProcessModules(GetCurrentProcess(), all.as_mut_ptr(), size_of_val(&all[..]) as u32, &mut bytes) }.as_bool() {
        return None;
    }
    all.truncate(bytes as usize / size_of::<HMODULE>());
    all.into_iter().find_map(|module| {
        let (base, path) = super::startup_profiles::module(module.0 as usize).filter(|(_, path)| is_plugin(path))?;
        let info = larp_pe::ImageInfo::parse(&std::fs::read(path).ok()?).ok()?;
        Some((base, super::streamline::loader_slot(&info.imports, info.size_of_image)?))
    })
}

/// Between `slInit`, which loads the plugins, and `slSetD3DDevice`, with which they begin: the plugin of DLSS-G gets the driver's functions through here.
pub(super) fn before_the_device() {
    if !asked() || LOOKUP.load(Relaxed) != 0 {
        return;
    }
    let put = match plugin() {
        // SAFETY: a slot of a library that stays, read from its own file. The plugin has not begun.
        Some((base, slot)) => unsafe { put(base + slot as usize, lookup as *const () as usize, &LOOKUP) }.map_err(|e| e.to_string()),
        None => Err("its plugin is another one".to_owned()),
    };
    if let Err(why) = put {
        tracing::info!("frame generation: gaps before late frames stay ({why})");
    }
}

/// Streamline is set up on `device`: from here on.
pub(super) fn start(device: &ID3D12Device) {
    if LOOKUP.load(Relaxed) == 0 || INDEX.load(Relaxed) != 0 {
        return;
    }
    match catch(device) {
        Ok(()) => {
            let began = std::thread::Builder::new().name("fg-gaps".into()).spawn(|| {
                use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
                // SAFETY: this thread's own. It sleeps but for a moment in each frame.
                let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
                watch();
            });
            ON.store(began.is_ok(), Relaxed);
            tracing::info!("frame generation: gaps before late frames are filled, also at camera cuts (LARP_PC_FG_FILL_GAPS=1)");
        }
        Err(why) => tracing::info!("frame generation: gaps before late frames stay ({why})"),
    }
}

/// Takes the three functions' places in the tables that all queues and all chains share.
fn catch(device: &ID3D12Device) -> Result<(), String> {
    let desc = DXGI_SWAP_CHAIN_DESC1 {
        Width: 64,
        Height: 64,
        Format: DXGI_FORMAT_R8G8B8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 2,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        ..Default::default()
    };
    // SAFETY: a queue and a chain of our own, only for their tables, which stay as long as the libraries do.
    let made = unsafe {
        device.CreateCommandQueue::<ID3D12CommandQueue>(&D3D12_COMMAND_QUEUE_DESC::default()).and_then(|queue| {
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let chain = factory.CreateSwapChainForComposition(&queue, &desc, None)?.cast::<IDXGISwapChain3>()?;
            Ok((queue, chain))
        })
    };
    let (queue, chain) = made.map_err(|e| format!("no queue or chain to look at: {e}"))?;
    // SAFETY: an object of COM's begins with its table.
    let (queues, chains) = unsafe { (*(queue.as_raw() as *const usize), *(chain.as_raw() as *const usize)) };
    let places = [
        (chains + std::mem::offset_of!(IDXGISwapChain3_Vtbl, GetCurrentBackBufferIndex), index as *const () as usize, &INDEX),
        (queues + std::mem::offset_of!(ID3D12CommandQueue_Vtbl, Signal), signal as *const () as usize, &SIGNAL),
        (queues + std::mem::offset_of!(ID3D12CommandQueue_Vtbl, Wait), wait as *const () as usize, &WAIT),
    ];
    // SAFETY: places of live tables.
    if places.iter().any(|(place, ..)| !of_windows(unsafe { *(*place as *const usize) })) {
        return Err("another program has these functions already".into());
    }
    for (place, ours, was) in places {
        // SAFETY: a place of this function's, and ours has its form.
        unsafe { put(place, ours, was) }.map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn only_where_somebody_asks_for_it() {
        for off in [None, Some(""), Some("0"), Some(" off "), Some("false"), Some("no"), Some("2")] {
            assert!(!wanted(off), "{off:?}");
        }
        for on in ["1", " on ", "true", "yes"] {
            assert!(wanted(Some(on)), "{on}");
        }
    }

    #[test]
    fn the_plugin_is_known_by_its_name_or_by_its_folder() {
        assert!(is_plugin(Path::new(r"C:\tequila\streamline\sl.dlss_g.dll")));
        assert!(is_plugin(Path::new(r"C:\ProgramData\NVIDIA\NGX\models\sl_dlss_g_override_0\versions\134672\files\1B0_E658700.dll")));
        assert!(!is_plugin(Path::new(r"C:\ProgramData\NVIDIA\NGX\models\sl_common_override_0\versions\134672\files\1B0_E658700.dll")));
        assert!(!is_plugin(Path::new(r"C:\tequila\streamline\sl.common.dll")));
    }

    #[test]
    fn one_long_frame_does_not_space_the_pictures() {
        let (mut spacing, mut now) = (Spacing::new(), Instant::now());
        for i in 0..60 {
            now += 25 * MS;
            let said = if i == 30 { 43.0 } else { 25.0 };
            assert_eq!(spacing.middle(said, now), 25.0, "frame {i}");
        }
    }

    #[test]
    fn another_frame_rate_is_followed() {
        let (mut spacing, mut now) = (Spacing::new(), Instant::now());
        let mut last = 0.0;
        for i in 0..20 {
            now += 25 * MS;
            last = spacing.middle(if i < 10 { 25.0 } else { 33.3 }, now);
            assert_eq!(last, if i < 14 { 25.0 } else { 33.3 }, "frame {i}");
        }
        assert_eq!(last, 33.3);
        // Behind a menu nothing of before counts.
        assert_eq!(spacing.middle(16.7, now + 300 * MS), 16.7);
    }

    #[test]
    fn the_beat_hardly_follows_a_late_frame() {
        let (mut beat, mut now) = (Beat::new(), Instant::now());
        assert!(beat.next().is_none());
        for value in 1..=100 {
            now += 25 * MS;
            beat.finishes(value, now);
        }
        assert!((beat.ms - 25.0).abs() < 0.01);
        assert_eq!(beat.next().map(|(next, _)| (next - now).as_millis()), Some(25));
        now += 43 * MS;
        beat.finishes(101, now);
        assert!((beat.ms - 25.5).abs() < 0.01, "{}", beat.ms);
        // A loading screen is no beat.
        beat.finishes(102, now + 900 * MS);
        assert!((beat.ms - 25.5).abs() < 0.01);
    }

    #[test]
    fn no_gap_is_filled_where_frames_are_short_or_long() {
        for (ms, fills) in [(8.4, false), (11.9, false), (16.7, true), (25.0, true), (33.3, true), (50.0, false)] {
            let beat = Beat { finished: Some(Instant::now()), ms, value: 1 };
            assert_eq!(beat.next().is_some(), fills, "{ms}");
        }
    }

    #[test]
    fn only_a_steady_run_is_filled() {
        let (mut run, mut now) = (Run::new(), Instant::now());
        let mut told = |run: &mut Run, pictures: u32| {
            now += 25 * MS;
            (run.pictures, run.told) = (pictures, Some(now));
            run.takes(now + MS, true)
        };
        for i in 1..STEADY {
            assert_eq!(told(&mut run, 3), None, "{i}");
        }
        assert_eq!(told(&mut run, 3), Some(3));
        // One frame without pictures, and it begins again.
        assert_eq!(told(&mut run, 1), None);
        assert_eq!(told(&mut run, 3), None);
    }

    #[test]
    fn functions_of_others_are_told_from_windows_own() {
        assert!(!of_windows(functions_of_others_are_told_from_windows_own as *const () as usize));
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
        // SAFETY: texts with an end, and a library that stays.
        let found = unsafe { GetProcAddress(LoadLibraryA(c"dxgi.dll".as_ptr().cast()), c"CreateDXGIFactory2".as_ptr().cast()) };
        assert!(of_windows(found.unwrap() as usize));
    }
}
