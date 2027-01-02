//! Apex Neural Rendering (ANR), called through its C interface: a picture made larger (Super Resolution), the same with the noise of rays taken out
//! (Ray Reconstruction), and pictures between two frames, on cards of every maker.
//!
//! **The library is not a part of Tequila.** Apex Compute makes it and does not allow others to pass it on (apex-compute/ANR#9), so the player gets it from
//! <https://github.com/apex-compute/ANR> and puts it into a folder. This crate knows neither the engine nor the settings: it loads that folder's
//! `anr.dll`, makes features and records their work into lists of Direct3D 12. Textures are plain pointers here (`ID3D12Resource*`).
//!
//! What to know of the library (0.2.0):
//! - To begin takes seconds, once for each run of the program; a feature after that takes less than a second. Both can be done on another thread while
//!   pictures are made.
//! - It watches the card's queues and lists. What a list does after a picture was recorded into it goes into a list of the library's. So a picture is
//!   best the last work of its list.
//! - What it says goes to the caller's log ([`Level`]), at most [`MOST_LINES`] lines, so that a fault in each frame does not fill the disk.
mod abi;

use std::ffi::{CStr, c_char, c_void};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub use abi::{AUTO_EXPOSURE, DEPTH_INVERTED, HDR, ROUGHNESS_AS_PAINTED, VECTORS_AS_DRAWN, VECTORS_JITTERED};

/// The library's file, in the folder the player put it into.
pub const LIBRARY: &str = "anr.dll";
/// The version this was written for and tried with.
pub const TRIED_WITH: &str = "0.2.0";
/// So many pictures between two frames at the most: six times the frames.
pub const MOST_BETWEEN: u32 = 5;
/// So many lines of the library's go into the log; errors have as many again of their own.
pub const MOST_LINES: u32 = 150;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Error,
    Warning,
    Info,
}

/// Who writes down what the library says. Called on any thread.
pub type Tell = fn(Level, &str);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Upscaler,
    Rays,
    Frames,
}

impl Kind {
    fn number(self) -> i32 {
        match self {
            Kind::Upscaler => abi::UPSCALER,
            Kind::Rays => abi::RAYS,
            Kind::Frames => abi::FRAMES,
        }
    }
}

/// What the library can do on this card.
#[derive(Clone, Debug)]
pub struct Able {
    /// The way it takes on this card (`cuda`, `linalg`, `portable`...).
    pub path: String,
    pub card: String,
    /// Pictures between two frames.
    pub most_between: u32,
    /// What it adds to that, if anything.
    pub note: String,
}

/// The library, begun on a card's device. It ends with the last feature and the last of these.
pub struct Library {
    table: abi::Interface,
    context: *mut c_void,
}

// SAFETY: names of the library's. Making features beside the recording of pictures was tried; a feature itself is used by one thread at a time.
unsafe impl Send for Library {}
// SAFETY: as above.
unsafe impl Sync for Library {}

impl Drop for Library {
    fn drop(&mut self) {
        if let Some(shutdown) = self.table.shutdown {
            // SAFETY: begun by the library, and no feature of it is left: each holds this.
            unsafe { shutdown(self.context) };
        }
    }
}

static TELL: std::sync::OnceLock<Tell> = std::sync::OnceLock::new();

/// How many lines were written down, and how many errors.
struct Lines([AtomicU32; 2]);

impl Lines {
    /// Whether one more goes into the log, and whether it is the last of its kind.
    fn one_more(&self, level: Level) -> (bool, bool) {
        let n = self.0[usize::from(level == Level::Error)].fetch_add(1, Relaxed);
        (n < MOST_LINES, n + 1 == MOST_LINES)
    }
}

unsafe extern "C" fn log(level: i32, text: *const c_char, _: *mut c_void) {
    static SAID: Lines = Lines([AtomicU32::new(0), AtomicU32::new(0)]);
    let level = match level {
        1 => Level::Error,
        2 => Level::Warning,
        3 => Level::Info,
        _ => return,
    };
    let Some(tell) = TELL.get() else { return };
    if text.is_null() {
        return;
    }
    let (goes, last) = SAID.one_more(level);
    if goes {
        // SAFETY: a text with an end, there for the call.
        tell(level, unsafe { CStr::from_ptr(text) }.to_string_lossy().trim_end());
    }
    if last {
        tell(level, "(it said so much already: no more of this kind is written down)");
    }
}

fn text(chars: &[c_char]) -> String {
    let bytes: Vec<u8> = chars.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

impl Library {
    /// Loads the library in `folder` and begins it on a device, which takes seconds.
    ///
    /// # Safety
    /// `device` is a live `ID3D12Device`, and stays for as long as this and its features do.
    pub unsafe fn begin(folder: &Path, device: *mut c_void, tell: Tell) -> Result<Arc<Library>, String> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
        let _ = TELL.set(tell);
        let file = folder.join(LIBRARY);
        if !file.is_file() {
            return Err(format!("there is no {}", file.display()));
        }
        let wide: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: a text with an end; the library stays loaded, also after it was ended: its hooks may outlive it.
        let module = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
        if module.is_null() {
            // SAFETY: a plain question.
            return Err(format!("{} does not load (Windows says {})", file.display(), unsafe { GetLastError() }));
        }
        // SAFETY: as above.
        let get = unsafe { GetProcAddress(module, c"anrGetInterface".as_ptr().cast()) }.ok_or("it has no anrGetInterface: another version, or another library")?;
        // SAFETY: the export by its header.
        let get: abi::GetInterface = unsafe { std::mem::transmute(get) };
        // SAFETY: numbers and functions that may be missing: nought is a value of each.
        let mut table: abi::Interface = unsafe { std::mem::zeroed() };
        table.size = size_of::<abi::Interface>() as u32;
        // SAFETY: a place for the answer, with its size.
        let said = unsafe { get(abi::VERSION, &mut table) };
        if said != 0 {
            return Err(format!("it does not know interface 1.0 ({said}): Tequila was tried with version {TRIED_WITH}"));
        }
        let init = table.init.ok_or("its table of functions is not whole")?;
        if table.able.is_none() || table.create.is_none() || table.destroy.is_none() || table.upscale.is_none() || table.rays.is_none() || table.between.is_none() {
            return Err("its table of functions is not whole".into());
        }
        // SAFETY: numbers and pointers that may be null.
        let mut asked: abi::Init = unsafe { std::mem::zeroed() };
        asked.size = size_of::<abi::Init>() as u32;
        asked.version = abi::VERSION;
        asked.backend = abi::D3D12;
        asked.app_name = c"Tequila".as_ptr();
        asked.log_level = 3;
        asked.log = Some(log);
        asked.device = device;
        let mut context = std::ptr::null_mut();
        // SAFETY: a description that lives for the call, a live device, a place for the answer.
        let said = unsafe { init(&asked, &mut context) };
        if said != 0 || context.is_null() {
            return Err(format!("it does not begin: {}", why(&table, std::ptr::null_mut(), said)));
        }
        Ok(Arc::new(Library { table, context }))
    }

    fn check(&self, said: abi::Said) -> Result<(), String> {
        if said == 0 { Ok(()) } else { Err(why(&self.table, self.context, said)) }
    }

    /// Whether it does this on this card, or why not.
    pub fn able(&self, kind: Kind) -> Result<Able, String> {
        // SAFETY: numbers and characters.
        let mut able: abi::Able = unsafe { std::mem::zeroed() };
        able.size = size_of::<abi::Able>() as u32;
        // SAFETY: begun by the library; a place for the answer, with its size.
        self.check(unsafe { self.table.able.ok_or("it cannot be asked")?(self.context, kind.number(), &mut able) })?;
        let note = text(&able.reason);
        if able.supported == 0 {
            return Err(if note.is_empty() { "it does not do that on this card".into() } else { note });
        }
        Ok(Able { path: text(&able.path), card: text(&able.card), most_between: able.most_frames.min(MOST_BETWEEN), note })
    }

    /// Makes what upscales, with Ray Reconstruction if `rays`. `flags`: this crate's numbers for them.
    pub fn upscaler(self: &Arc<Self>, rays: bool, render: [u32; 2], output: [u32; 2], flags: u32) -> Result<Feature, String> {
        let kind = if rays { Kind::Rays } else { Kind::Upscaler };
        self.make(kind, render, output, flags, 0, 0)
    }

    /// Makes what draws pictures between frames of this size and format (`DXGI_FORMAT`).
    pub fn frames(self: &Arc<Self>, size: [u32; 2], format: u32, bright: bool) -> Result<Feature, String> {
        self.make(Kind::Frames, [0; 2], size, if bright { HDR } else { 0 }, format, MOST_BETWEEN)
    }

    fn make(self: &Arc<Self>, kind: Kind, render: [u32; 2], output: [u32; 2], flags: u32, format: u32, most: u32) -> Result<Feature, String> {
        let asked = abi::Create {
            size: size_of::<abi::Create>() as u32,
            next: std::ptr::null(),
            feature: kind.number(),
            list: std::ptr::null_mut(),
            render,
            output,
            quality: 3,
            flags,
            model: std::ptr::null(),
            program: std::ptr::null(),
            path: std::ptr::null(),
            planes: [0.1, 10000.0],
            frames: abi::CreateFrames { format, transfer: 0, nits: 80.0, most: most.max(1), no_cuts: 0, cut_degrees: 45.0, check_hudless: 0, model: 0 },
        };
        let mut handle = std::ptr::null_mut();
        // SAFETY: begun by the library; a description that lives for the call, a place for the answer.
        self.check(unsafe { self.table.create.ok_or("it makes nothing")?(self.context, &asked, &mut handle) })?;
        if handle.is_null() {
            return Err("it made nothing and did not say why".into());
        }
        Ok(Feature { library: self.clone(), handle, kind })
    }
}

fn why(table: &abi::Interface, context: *mut c_void, said: abi::Said) -> String {
    let read = |text: *const c_char| {
        // SAFETY: the library's texts have an end and stay until its next call on this thread.
        (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_string_lossy().trim().to_owned()).filter(|t| !t.is_empty())
    };
    // SAFETY: plain questions; the context may be none.
    let (name, last) = unsafe { (table.name_of.and_then(|f| read(f(said))), table.last_error.and_then(|f| read(f(context)))) };
    [Some(format!("{said}")), name, last].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// Something the library made: an upscaler, with Ray Reconstruction or without, or a maker of pictures between frames.
pub struct Feature {
    library: Arc<Library>,
    handle: *mut c_void,
    kind: Kind,
}

// SAFETY: the library's name for something, used by one thread at a time.
unsafe impl Send for Feature {}

impl Drop for Feature {
    /// (Only when the card is through with all it recorded.)
    fn drop(&mut self) {
        if let Some(destroy) = self.library.table.destroy {
            // SAFETY: made by the library, and nobody uses it any more.
            unsafe { destroy(self.library.context, self.handle) };
        }
    }
}

/// A picture to be made larger. What is read is a shader's to read, `out` is there to be written.
#[derive(Clone, Copy)]
pub struct Picture {
    pub color: *mut c_void,
    pub depth: *mut c_void,
    pub vectors: *mut c_void,
    /// May be null.
    pub exposure: *mut c_void,
    pub out: *mut c_void,
    pub render: [u32; 2],
    pub jitter: [f32; 2],
    pub vectors_scale: [f32; 2],
    pub before_exposure: f32,
    pub planes: [f32; 2],
    pub reset: bool,
}

/// What Ray Reconstruction wants to know on top: how the surfaces are, and the camera (vectors are rows).
#[derive(Clone, Copy)]
pub struct Surfaces {
    pub diffuse: *mut c_void,
    pub specular: *mut c_void,
    /// In the world, with the roughness as the fourth part.
    pub normals: *mut c_void,
    /// How far mirrored light came.
    pub distance: *mut c_void,
    /// How mirrored things moved; may be null.
    pub mirrored: *mut c_void,
    pub camera: Option<([[f32; 4]; 4], [[f32; 4]; 4])>,
}

/// One of `count` pictures between the last frame and this one.
#[derive(Clone, Copy)]
pub struct Between {
    pub picture: *mut c_void,
    pub depth: *mut c_void,
    pub vectors: *mut c_void,
    pub into: *mut c_void,
    pub depth_size: [u32; 2],
    pub vectors_size: [u32; 2],
    pub count: u32,
    /// From 1 on.
    pub index: u32,
    pub frame: u64,
    pub vectors_scale: [f32; 2],
    pub jitter: [f32; 2],
    pub planes: [f32; 2],
    pub bright: bool,
    pub inverted: bool,
    pub jittered: bool,
    pub reset: bool,
    /// From this frame's screen to the last one's, and back.
    pub to_before: [[f32; 4]; 4],
    pub from_before: [[f32; 4]; 4],
    /// Right, up, forward.
    pub axes: [[f32; 3]; 3],
}

/// What a feature says of itself.
#[derive(Clone, Debug)]
pub struct Info {
    pub model: String,
    pub path: String,
    pub precision: String,
    /// Memory of the card.
    pub bytes: u64,
}

impl Picture {
    fn told(&self) -> abi::Upscale {
        let read = |t| abi::Resource::texture(t, abi::READ);
        abi::Upscale {
            size: size_of::<abi::Upscale>() as u32,
            next: std::ptr::null(),
            color: read(self.color),
            depth: read(self.depth),
            vectors: read(self.vectors),
            out: abi::Resource::texture(self.out, abi::WRITTEN),
            exposure: read(self.exposure),
            masks: [abi::Resource::NONE; 2],
            offsets: [[0; 2]; 4],
            render: self.render,
            jitter: self.jitter,
            vectors_scale: self.vectors_scale,
            before_exposure: self.before_exposure,
            exposure_scale: 1.0,
            planes: ordered(self.planes),
            has_projection: 0,
            projection: [[0.0; 4]; 4],
            reset: u32::from(self.reset),
            has_flags: 0,
            flags: 0,
        }
    }
}

/// Near before far (an engine with its depth the other way round may name them so too).
fn ordered([a, b]: [f32; 2]) -> [f32; 2] {
    [a.min(b), a.max(b)]
}

impl Feature {
    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn info(&self) -> Option<Info> {
        // SAFETY: numbers and characters.
        let mut info: abi::Info = unsafe { std::mem::zeroed() };
        info.size = size_of::<abi::Info>() as u32;
        // SAFETY: made by the library; a place for the answer, with its size.
        let said = unsafe { self.library.table.info?(self.library.context, self.handle, &mut info) };
        (said == 0).then(|| Info { model: text(&info.model), path: text(&info.path), precision: text(&info.precision), bytes: info.vram })
    }

    /// Records a picture without Ray Reconstruction.
    ///
    /// # Safety
    /// `list` is an open `ID3D12GraphicsCommandList` of the device this was begun on; the textures are as [`Picture`] says, and they and this stay
    /// until the card is through with the list.
    pub unsafe fn upscale(&mut self, list: *mut c_void, picture: &Picture) -> Result<(), String> {
        let call = self.library.table.upscale.filter(|_| self.kind == Kind::Upscaler).ok_or("it was not made for that")?;
        // SAFETY: the caller's.
        self.library.check(unsafe { call(self.library.context, self.handle, list, &picture.told()) })
    }

    /// Records a picture with Ray Reconstruction.
    ///
    /// # Safety
    /// As [`Self::upscale`].
    pub unsafe fn reconstruct(&mut self, list: *mut c_void, picture: &Picture, surfaces: &Surfaces) -> Result<(), String> {
        let call = self.library.table.rays.filter(|_| self.kind == Kind::Rays).ok_or("it was not made for that")?;
        let read = |t| abi::Resource::texture(t, abi::READ);
        let (view, projection) = surfaces.camera.unwrap_or_default();
        let has = u32::from(surfaces.camera.is_some());
        let told = abi::Rays {
            size: size_of::<abi::Rays>() as u32,
            next: std::ptr::null(),
            base: picture.told(),
            diffuse: read(surfaces.diffuse),
            specular: read(surfaces.specular),
            normals: read(surfaces.normals),
            roughness: abi::Resource::NONE,
            distance: read(surfaces.distance),
            mirrored: read(surfaces.mirrored),
            offsets: [[0; 2]; 5],
            packed: 1,
            has_view: has,
            view,
            has_projection: has,
            projection,
        };
        // SAFETY: the caller's.
        self.library.check(unsafe { call(self.library.context, self.handle, list, &told) })
    }

    /// Records one picture between two frames. Whether it is one: the library makes none over a cut, and leaves the newer frame there.
    ///
    /// # Safety
    /// As [`Self::upscale`], with the textures of [`Between`].
    pub unsafe fn between(&mut self, list: *mut c_void, b: &Between) -> Result<bool, String> {
        let call = self.library.table.between.filter(|_| self.kind == Kind::Frames).ok_or("it was not made for that")?;
        let read = |t| abi::Resource::texture(t, abi::READ);
        let mut disabled = 0;
        let told = abi::Between {
            size: size_of::<abi::Between>() as u32,
            next: std::ptr::null(),
            picture: read(b.picture),
            depth: read(b.depth),
            vectors: read(b.vectors),
            into: abi::Resource::texture(b.into, abi::WRITTEN),
            hudless: abi::Resource::NONE,
            interface: abi::Resource::NONE,
            real: abi::Resource::NONE,
            disabled: abi::Resource::NONE,
            offsets: [[0; 2]; 2],
            depth_part: [0, 0, b.depth_size[0], b.depth_size[1]],
            vectors_part: [0, 0, b.vectors_size[0], b.vectors_size[1]],
            count: b.count,
            index: b.index,
            at: 0.0,
            frame: b.frame,
            vectors_scale: b.vectors_scale,
            jitter: b.jitter,
            planes: ordered(b.planes),
            transfer: 0,
            hdr: u32::from(b.bright),
            inverted: u32::from(b.inverted),
            infinite: 0,
            jittered: u32::from(b.jittered),
            mirrored: [0; 2],
            reset: u32::from(b.reset),
            with_interface: 0,
            has_clip: 1,
            to_before: b.to_before,
            from_before: b.from_before,
            has_axes: 1,
            right: b.axes[0],
            up: b.axes[1],
            forward: b.axes[2],
            was_disabled: &mut disabled,
        };
        // SAFETY: the caller's; the place for the answer is there for the call.
        self.library.check(unsafe { call(self.library.context, self.handle, list, &told) })?;
        Ok(disabled == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_the_library_says_so() {
        let folder = std::env::temp_dir().join("tequila-anr-nothing-here");
        // SAFETY: nothing is loaded, so the device is not looked at.
        let why = unsafe { Library::begin(&folder, std::ptr::null_mut(), |_, _| ()) }.err().unwrap();
        assert!(why.starts_with("there is no ") && why.ends_with(LIBRARY), "{why}");
    }

    #[test]
    fn the_log_has_an_end_and_errors_have_one_of_their_own() {
        let lines = Lines([AtomicU32::new(0), AtomicU32::new(0)]);
        let went = (0..MOST_LINES * 2).filter(|_| lines.one_more(Level::Info).0).count();
        assert_eq!(went, MOST_LINES as usize);
        assert!(!lines.one_more(Level::Warning).0, "warnings count with the rest");
        assert_eq!(lines.one_more(Level::Error), (true, false));
        let last = (2..=MOST_LINES + 5).filter(|_| lines.one_more(Level::Error).1).count();
        assert_eq!(last, 1, "the end is said once");
    }

    #[test]
    fn a_missing_texture_is_none_and_the_planes_are_in_order() {
        assert_eq!(abi::Resource::texture(std::ptr::null_mut(), abi::READ).kind, 0);
        assert_eq!(ordered([5000.0, 0.1]), [0.1, 5000.0]);
        assert_eq!(text(&[b'c' as c_char, b'u' as c_char, 0, b'x' as c_char]), "cu");
    }
}
