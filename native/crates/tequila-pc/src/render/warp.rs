//! Frame Warp (`docs/PC_RENDER.md`, "Frame Warp"): right before a picture is shown it is turned to where the camera looks by then.
//!
//! A picture is made from what the mouse and the right stick said when its frame began, and is shown some milliseconds later. What they said since is
//! known ([`tequila_input::aim`]), and how far that turns the camera is foretold from it ([`foretell`]). NVIDIA's `nvngx_latewarp.dll` (a player's own
//! copy, in a folder DLSS's is looked for in) takes the picture, its depth and both cameras, and turns it. A turn brings a strip into view that was not
//! drawn: it shows the picture's edge mirrored, which `shaders/warp_edges.hlsl` lays around it before.
//!
//! Our programs ([`own`]) are the default, and the fallback when the requested library is unavailable or fails.
//!
//! The interface is no part of the picture and stays where it is. A picture the engine drew it into (`LARP_UI_PLANE_4K=0`) is not turned: the
//! interface would swim with it.
//!
//! A frame's depth and camera come from [`generate`], as those for generated pictures do. With DLSS making those, the engine's picture is turned before
//! they are made, about the eye alone, and DLSS is told of the turn by a field of where everything went. From Darner's `dlss/framewarp.rs` and
//! Tequila's `crates/larp-gpu/src/framewarp.rs` (GPL-3.0-or-later).
use std::any::Any;
use std::ffi::{CString, c_void};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::*};
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};
use std::sync::{Arc, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::dlss::{self, Map, NGX, ONE, Params, held, well};
use super::generate::{self, Inputs, Lie, View, turn};
use super::passes::{self, Pass};

mod foretell;
mod own;
mod still;

pub(super) use foretell::ConsumedInput;
use foretell::{CameraTuning, now_ns, orbit_view, pose};
use own::{Own, Target};

/// NGX's number for it.
const FEATURE: i32 = 15;
const LIBRARY: &str = super::nvidia_files::LATE;
/// The library's version whose names for things are known.
const KNOWN: u16 = 310;
/// As far as it turns a picture if nothing is said, in degrees. From 2 on the library works another way, which leaves holes.
const USUAL_REACH: f32 = 1.9;

// ---- What is wanted -----------------------------------------------------------------------------------------------------------------------

static ASKED: AtomicBool = AtomicBool::new(false);
static REACH: AtomicU32 = AtomicU32::new(USUAL_REACH.to_bits());
/// It failed: not until the next start.
static GAVE_UP: AtomicBool = AtomicBool::new(false);
/// NVIDIA's library failed: ours do it until the next start.
static WITHOUT_NVIDIA: AtomicBool = AtomicBool::new(false);
/// Whose the last picture that was turned is.
static BY_NVIDIA: AtomicBool = AtomicBool::new(false);

/// The player wants it, or not any more. Any thread, any time.
pub(crate) fn ask(on: bool) {
    if on {
        listen();
    }
    if ASKED.swap(on, Relaxed) != on {
        AGAIN.fetch_add(1, Relaxed);
        note(Now::Ready);
        tracing::info!("Frame Warp: {}", if on { "asked for" } else { "off" });
    }
}

/// How far it may turn a picture, in degrees; none: as usual.
pub(crate) fn ask_reach(degrees: Option<f64>) {
    let reach = degrees.map_or(USUAL_REACH, |d| d as f32).clamp(0.5, 15.0);
    if REACH.swap(reach.to_bits(), Relaxed) != reach.to_bits() {
        tracing::info!("Frame Warp: at most {reach}° from here on");
    }
}

/// What the environment says beyond the settings (`LARP_FRAME_WARP_...`), once.
struct Tuning {
    camera: CameraTuning,
    /// NVIDIA's library only when explicitly requested, as in larp-gpu's framewarp.rs.
    nvidia: bool,
    /// With generated pictures too (`WITH_FG`), told of the turn (`FG_FIELD`).
    generated: bool,
    field: bool,
    /// How much of the picture is mirrored on each side (`EDGE_PAD`).
    edge: u32,
    /// So late does what was read count (`INPUT_DELAY_MS`), to see what it does.
    late_ns: u64,
    /// Every turn is in the log (`TRACE`).
    trace: bool,
}

fn yes(value: Option<&str>, usual: bool) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => false,
        Some("1" | "on" | "true" | "yes") => true,
        _ => usual,
    }
}

/// 96 pixels unless a number is given, in steps of a group of the program's.
fn edge(value: Option<&str>) -> u32 {
    value.and_then(|v| v.trim().parse::<u32>().ok()).unwrap_or(96).min(256) / 8 * 8
}

/// Tequila's word for the library is `ngx`; any other word asks for ours.
fn nvidia_said(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim().eq_ignore_ascii_case("ngx"))
}

fn tuning() -> &'static Tuning {
    static TUNING: OnceLock<Tuning> = OnceLock::new();
    TUNING.get_or_init(|| {
        let said = |name: &str| std::env::var(format!("LARP_FRAME_WARP_{name}")).ok();
        let late = said("INPUT_DELAY_MS").and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
        Tuning {
            camera: CameraTuning::parse(said("ORBIT").as_deref(), said("PITCH").as_deref()),
            nvidia: nvidia_said(said("BACKEND").as_deref()),
            generated: yes(said("WITH_FG").as_deref(), true),
            field: yes(said("FG_FIELD").as_deref(), true),
            edge: edge(said("EDGE_PAD").as_deref()),
            late_ns: (late.clamp(0.0, 50.0) * 1e6) as u64,
            trace: yes(said("TRACE").as_deref(), false),
        }
    })
}

fn camera_tuning() -> &'static CameraTuning {
    &tuning().camera
}

/// A file's version, from what Windows keeps of it in the file.
fn version(file: &[u8]) -> Option<[u16; 4]> {
    let start = [0xfeef_04bd_u32.to_le_bytes(), 0x0001_0000_u32.to_le_bytes()].concat();
    let at = file.windows(start.len()).position(|w| w == start)?;
    let word = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
    let (most, least) = (word(at + 8)?, word(at + 12)?);
    Some([(most >> 16) as u16, most as u16, (least >> 16) as u16, least as u16])
}

fn known(version: Option<[u16; 4]>) -> Result<(), String> {
    match version {
        Some([KNOWN, ..]) => Ok(()),
        Some(v) => Err(format!("{LIBRARY} is version {}.{}.{}.{}, and only {KNOWN} is known", v[0], v[1], v[2], v[3])),
        None => Err(format!("{LIBRARY} has no version")),
    }
}

/// Why NVIDIA's library cannot be used, if it cannot. Looked at once, when DLSS is ready.
fn library() -> Result<(), String> {
    static FOUND: OnceLock<Result<(), String>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let said = look();
            if let Err(why) = &said {
                tracing::info!("Frame Warp: by programs of our own: {why}");
            }
            said
        })
        .clone()
}

fn look() -> Result<(), String> {
    let file = super::nvidia_files::folders().iter().map(|f| f.join(LIBRARY)).find(|f| f.is_file());
    let file = file.ok_or_else(|| format!("{LIBRARY} is nowhere"))?;
    let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    known(version(&bytes))?;
    tracing::info!("Frame Warp: {} is version {:?}", file.display(), version(&bytes).unwrap_or_default());
    Ok(())
}

/// Whether NVIDIA's library is to turn the pictures. (Not in the first person: there the eye moves on too, and the hands have to stay.)
fn nvidias() -> bool {
    tuning().nvidia && !WITHOUT_NVIDIA.load(Relaxed) && dlss::there() && library().is_ok()
}

/// Whether frames are to be gathered for it.
pub(super) fn wanted() -> bool {
    ASKED.load(Relaxed) && !GAVE_UP.load(Relaxed)
}

// ---- How it stands -----------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Now {
    /// The last picture had nothing to be turned for.
    Ready,
    Turns,
    /// Another generator than DLSS makes pictures, or the environment keeps it from those, or there is black beside them.
    Aside,
    /// DLSS refused the field.
    FieldRefused,
    /// By how much the mouse turns the camera is not known yet.
    Learns,
    /// Nothing says how the picture was seen.
    NoFrame,
    /// The interface is in the picture.
    Within,
}

static NOW: AtomicU8 = AtomicU8::new(Now::Ready as u8);
static AGE: AtomicU32 = AtomicU32::new(0);
static DEGREES: AtomicU32 = AtomicU32::new(0);
static TURNED: AtomicU64 = AtomicU64::new(0);

fn note(now: Now) {
    NOW.store(now as u8, Relaxed);
}

/// The same for the figures: how it stands, how old what the last picture was turned for was (milliseconds), and by how many degrees.
pub(super) fn stands() -> Option<tequila_overlay::Warp> {
    use tequila_overlay::WarpState as Is;
    if !ASKED.load(Relaxed) {
        return None;
    }
    let is = if GAVE_UP.load(Relaxed) {
        Is::NgxFailed
    } else {
        match NOW.load(Relaxed) {
            n if n == Now::Turns as u8 => Is::Active,
            n if n == Now::Aside as u8 => Is::BlockedByFg,
            n if n == Now::FieldRefused as u8 => Is::FieldRefused,
            n if n == Now::Learns as u8 => Is::CalibratingMouse,
            _ => Is::Ready,
        }
    };
    Some(tequila_overlay::Warp {
        state: is,
        with_fg: tuning().generated,
        gpu_us: 0,
        age_ms: f32::from_bits(AGE.load(Relaxed)),
        warp_deg: f32::from_bits(DEGREES.load(Relaxed)),
    })
}

/// How it stands, for a menu; nothing while it is off.
pub(crate) fn status() -> String {
    if !ASKED.load(Relaxed) {
        return String::new();
    }
    if GAVE_UP.load(Relaxed) {
        return "Off until the next start: it failed (the log says how).".into();
    }
    const WORDS: [&str; 7] = [
        "On: nothing to turn right now.",
        "",
        "Stands aside for this frame generation.",
        "Stands aside: DLSS frame generation refused what it needs, until the picture's size changes.",
        "Learns how far the mouse turns the camera.",
        "Waits for a frame of the game's world.",
        "Stands aside: the interface is drawn into the picture.",
    ];
    let now = NOW.load(Relaxed);
    if now == Now::Turns as u8 {
        let by = if BY_NVIDIA.load(Relaxed) { "NVIDIA's library" } else { "Tequila's own warp" };
        return format!("On: {by} turned the last picture by {:.2}°, for {:.1} ms.", f32::from_bits(DEGREES.load(Relaxed)), f32::from_bits(AGE.load(Relaxed)));
    }
    WORDS.get(usize::from(now)).copied().unwrap_or_default().into()
}

/// For the log's figures.
pub(super) fn line() -> Option<String> {
    ASKED.load(Relaxed).then(|| format!("Frame Warp: {} pictures turned. {}", TURNED.load(Relaxed), status()))
}

// ---- What the mouse and the stick say ----------------------------------------------------------------------------------------------------

/// Grows when what was learned of the camera's movement says nothing of the next: the view is locked or free again, counts were lost.
static AGAIN: AtomicU64 = AtomicU64::new(1);
static LOCKED: AtomicBool = AtomicBool::new(false);
static DRIVES: AtomicBool = AtomicBool::new(false);

fn listen() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| tequila_input::aim::tell(tequila_input::aim::Told { counts, taken, dropped, stick }));
}

/// The player does not look through the camera now (a wheel, a menu, a film).
fn locked() -> bool {
    let locked = !tequila_input::aim::looks();
    if LOCKED.swap(locked, Relaxed) != locked {
        AGAIN.fetch_add(1, Relaxed);
    }
    locked
}

fn counts(right: i32, down: i32) {
    if ASKED.load(Relaxed) && (right, down) != (0, 0) && !LOCKED.load(Relaxed) {
        let mut pose = pose();
        let (x, y) = pose.live_mouse;
        pose.push_mouse(now_ns(), x + i64::from(right), y + i64::from(down));
    }
}

fn taken(scale: [f32; 2]) {
    if ASKED.load(Relaxed) {
        let mut pose = pose();
        pose.consumed.scale = scale.map(f64::from);
        pose.consume_mouse(now_ns());
    }
}

fn dropped() {
    if ASKED.load(Relaxed) {
        let mut pose = pose();
        if pose.live_mouse != (pose.consumed.mouse_x, pose.consumed.mouse_y) {
            pose.consume_mouse(now_ns());
            AGAIN.fetch_add(1, Relaxed);
        }
    }
}

fn stick(right: f32, up: f32, drives: bool) {
    if !ASKED.load(Relaxed) {
        return;
    }
    DRIVES.store(drives, Relaxed);
    if !locked() {
        pose().integrate_stick(now_ns(), AGAIN.load(Relaxed), right, up);
    }
}

/// What the game had taken of both when its camera was read (`view`; none: that is not known, or the picture has nothing before it).
pub(super) fn seen(view: Option<View>) -> ConsumedInput {
    if !ASKED.load(Relaxed) {
        return ConsumedInput::default();
    }
    let mut pose = pose();
    let consumed = ConsumedInput {
        generation: AGAIN.load(Relaxed),
        first: crate::engine::first_person::viewing(),
        vehicle: DRIVES.load(Relaxed),
        frame_ns: now_ns(),
        ..pose.consumed
    };
    pose.latest = view.map(|view| (view, consumed));
    consumed
}

/// Where the camera of a frame of this size looks by now; none: hardly anywhere else. `about_the_eye`: it does not move.
fn foretold(view: &View, size: [u32; 2], taken: ConsumedInput, reset: bool, about_the_eye: bool) -> Option<Target> {
    #[cfg(test)]
    if let Some(to) = tests::told(view) {
        return Some(to);
    }
    let t = tuning();
    let fresh = reset
        || locked()
        || taken.generation != AGAIN.load(Relaxed)
        || taken.first != crate::engine::first_person::viewing()
        || taken.vehicle != DRIVES.load(Relaxed);
    let said = {
        let mut pose = pose();
        pose.knee = nvidias();
        pose.predict(view, taken, now_ns(), t.late_ns, fresh, f32::from_bits(REACH.load(Relaxed)).into())
    };
    note(if said.calibrating { Now::Learns } else { Now::Ready });
    let [right, up] = said.turn;
    let degrees = right.hypot(up).to_degrees();
    AGE.store((said.age_ms as f32).to_bits(), Relaxed);
    DEGREES.store((degrees as f32).to_bits(), Relaxed);
    if t.trace {
        tracing::info!("Frame Warp: {said:?} (the camera went {:?}, {:?} off), {taken:?}", said.observed, said.error);
    }
    let radius = if about_the_eye { 0.0 } else { said.radius };
    let moves = !about_the_eye && foretell::visible_translation(said.translation, view, size);
    if degrees < 0.02 && !moves {
        return None;
    }
    let mut to = orbit_view(view, right, up, radius);
    if moves {
        foretell::translate(&mut to, said.translation);
    }
    Some(Target { view: to, deep: taken.first || radius != 0.0, before: said.before })
}

// ---- The library's part -------------------------------------------------------------------------------------------------------------------

/// Goes when the last list that used it has run.
struct Feature {
    handle: usize,
    params: usize,
}

impl Drop for Feature {
    fn drop(&mut self) {
        let Some(ngx) = NGX.get() else { return };
        let _one = held(&ONE);
        // SAFETY: made by the library for us; no list uses it any more.
        unsafe {
            (ngx.release)(self.handle as *mut c_void);
            (ngx.destroy)(self.params as *mut Params);
        }
    }
}

impl Feature {
    /// `list` is open.
    fn new(list: &ID3D12GraphicsCommandList7, size: [u32; 2]) -> Result<Feature, String> {
        let ngx = NGX.get().ok_or("the driver's part is not there")?;
        let _one = held(&ONE);
        let mut params = std::ptr::null_mut();
        // SAFETY: a place for the answer.
        let said = unsafe { (ngx.allocate)(&mut params) };
        if !well(said) || params.is_null() {
            return Err(format!("no parameters ({said:#x})"));
        }
        let map = Map(params);
        for (name, value) in [(c"CreationNodeMask", 1), (c"VisibilityNodeMask", 1), (c"Latewarp.Output.Width", size[0]), (c"Latewarp.Output.Height", size[1])] {
            map.u32(name, value);
        }
        let mut handle = std::ptr::null_mut();
        // SAFETY: an open list of ours, the parameters just filled, a place for the answer.
        let said = unsafe { (ngx.create)(list.as_raw(), FEATURE, params, &mut handle) };
        if !well(said) || handle.is_null() {
            // SAFETY: made just now.
            unsafe { (ngx.destroy)(params) };
            return Err(format!("it is refused for {size:?} ({said:#x})"));
        }
        Ok(Feature { handle: handle as usize, params: params as usize })
    }
}

/// How a picture and its depth lie in the larger ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    size: [u32; 2],
    depth: [u32; 2],
    edge: u32,
    depth_edge: [u32; 2],
    format: DXGI_FORMAT,
}

impl Layout {
    fn new(size: [u32; 2], format: DXGI_FORMAT, depth: [u32; 2], edge: u32) -> Option<Layout> {
        const MOST: u32 = D3D12_REQ_TEXTURE2D_U_OR_V_DIMENSION;
        let mut depth_edge = [0; 2];
        for i in 0..2 {
            if size[i] < edge.max(1) || size[i] > MOST - 2 * edge || !(1..=MOST).contains(&depth[i]) {
                return None;
            }
            // (Each side by itself, to the nearest of the depth's.)
            depth_edge[i] = (edge * depth[i] + size[i] / 2) / size[i];
            if depth[i] + 2 * depth_edge[i] > MOST {
                return None;
            }
        }
        Some(Layout { size, depth, edge, depth_edge, format })
    }

    fn whole(&self) -> [u32; 2] {
        self.size.map(|n| n + 2 * self.edge)
    }

    fn whole_depth(&self) -> [u32; 2] {
        [0, 1].map(|i| self.depth[i] + 2 * self.depth_edge[i])
    }

    /// The camera that sees all of the larger one.
    fn camera(&self, view: &View) -> View {
        let mut wide = *view;
        for i in 0..2 {
            let part = f64::from(self.size[i]) / f64::from(self.whole()[i]);
            for j in 0..4 {
                wide.to_clip[j][i] *= part;
                wide.from_clip[i][j] /= part;
            }
        }
        wide
    }
}

/// Ours for pictures of one layout, at home between lists.
struct Made {
    layout: Layout,
    colour: ID3D12Resource,
    depth: ID3D12Resource,
    output: ID3D12Resource,
    feature: Feature,
}

/// The field for generated pictures, half as large as the picture on each side, at home.
#[derive(Clone)]
pub(super) struct Field {
    pub(super) texture: ID3D12Resource,
    pub(super) size: [u32; 2],
}

const EDGES: &[u8] = include_bytes!("../../shaders/warp_edges.dxil");
const FIELD: &[u8] = include_bytes!("../../shaders/warp_field.dxil");
const FIELD_WORDS: usize = 35;

/// A matrix as the library and our program read it: row by row.
fn floats(m: &[[f64; 4]; 4]) -> [f32; 16] {
    std::array::from_fn(|i| m[i / 4][i % 4] as f32)
}

/// What the field's program is told; none: it cannot say this turn at every place of the picture.
fn field_words(drawn: &View, turned: &View, size: [u32; 2]) -> Option<[u32; FIELD_WORDS]> {
    let to = |from: &View, to: &View| -> Option<[f32; 16]> {
        let m = floats(&from.to(to));
        // (Both numbers are largest at a corner, as long as nothing there is behind the camera.)
        let fits = |x: f32, y: f32| {
            let of = |i: usize| x * m[i] + y * m[i + 4] + m[i + 12];
            of(3) > 1e-6 && [0, 1].iter().all(|&i| (of(i) / of(3)).abs() <= 65504.0)
        };
        (m.iter().all(|v| v.is_finite()) && fits(-1.0, -1.0) && fits(1.0, -1.0) && fits(-1.0, 1.0) && fits(1.0, 1.0)).then_some(m)
    };
    if drawn.to_world[3] != turned.to_world[3] || drawn.to_clip != turned.to_clip {
        return None;
    }
    let mut words = [0; FIELD_WORDS];
    let matrices = [to(turned, drawn)?, to(drawn, turned)?];
    words.iter_mut().zip(matrices.iter().flatten()).for_each(|(w, v)| *w = v.to_bits());
    words[32..].copy_from_slice(&[size[0], size[1], u32::from(drawn.to_world == turned.to_world)]);
    Some(words)
}

/// A picture of the engine's: its texture, at home, its size, and the format it is seen in.
#[derive(Clone, Copy)]
pub(super) struct Picture<'a> {
    pub(super) texture: &'a ID3D12Resource,
    pub(super) size: [u32; 2],
    pub(super) format: DXGI_FORMAT,
}

/// What a list needs until it has run.
pub(super) type Keeps = Vec<Box<dyn Any + Send>>;

/// Copies the part of `size` that begins `edge` texels in, both ways, to the beginning of another texture.
///
/// # Safety
/// An open list; both textures are large enough, lie where copies read and write them, and live until it has run.
unsafe fn part(list: &ID3D12GraphicsCommandList7, from: &ID3D12Resource, to: &ID3D12Resource, size: [u32; 2], edge: u32) {
    let place = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: the texture is there for the call; nobody counts it.
        pResource: unsafe { std::mem::transmute_copy(r) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    let part = D3D12_BOX { left: edge, top: edge, front: 0, right: edge + size[0], bottom: edge + size[1], back: 1 };
    // SAFETY: the caller's.
    unsafe { list.CopyTextureRegion(&place(to), 0, 0, 0, &place(from), Some(&part)) };
}

/// Its programs, as a thread makes them.
struct Programs {
    own: Result<own::Programs, String>,
    field: Result<Pass, String>,
    edges: Option<Result<Pass, String>>,
}

#[derive(Default)]
enum Ahead {
    /// Nobody makes them yet.
    #[default]
    Nothing,
    Soon(Receiver<Programs>),
    There,
}

/// The present's.
#[derive(Default)]
pub(super) struct Warp {
    ahead: Ahead,
    edges: Option<Pass>,
    fields: Option<Pass>,
    made: Option<Arc<Made>>,
    own: Own,
    field: Option<Field>,
    still: still::Still,
    /// The picture that is shown instead of the engine's.
    shown: Option<(ID3D12Resource, [u32; 2], DXGI_FORMAT)>,
    /// With mirrored edges it failed; it goes on without.
    plain: bool,
    /// The size for which DLSS's generation refused a field.
    refused: Option<[u32; 2]>,
    frames: u32,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Made {}

impl Warp {
    /// Whether its programs are there. A thread makes them as soon as it is wanted, and no picture is turned until then: the first that was, in the
    /// middle of a drive, waited 70 to 110 ms for them. (`LARP_FRAME_WARP_AHEAD=0`: it does so.)
    fn ready(&mut self, device: &ID3D12Device) -> bool {
        if let Ahead::Nothing = self.ahead
            && std::env::var("LARP_FRAME_WARP_AHEAD").is_ok_and(|v| v.trim() == "0")
        {
            self.ahead = Ahead::There;
        }
        if let Ahead::Nothing = self.ahead {
            let (made, take) = sync_channel(1);
            let device = device.clone();
            let work = move || {
                let field = Pass::new(&device, FIELD, FIELD_WORDS as u32, 1, 1);
                let edges = nvidias().then(|| Pass::new(&device, EDGES, 8, 2, 2));
                let _ = made.send(Programs { own: own::Programs::new(&device), field, edges });
            };
            // (Without a thread they are made when a picture needs them.)
            let begun = std::thread::Builder::new().name("warp ahead".into()).spawn(work).is_ok();
            self.ahead = if begun { Ahead::Soon(take) } else { Ahead::There };
        }
        if let Ahead::Soon(take) = &self.ahead {
            match take.try_recv() {
                Ok(all) => {
                    // (What could not be made is tried again when a picture needs it, which says why.)
                    self.own.has(all.own.ok());
                    (self.fields, self.edges) = (all.field.ok(), all.edges.and_then(Result::ok));
                }
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {}
            }
            self.ahead = Ahead::There;
        }
        true
    }

    /// The picture the engine shows, turned: another one that is shown in its place, at home. None: it is shown as it is. `apart`: the interface is not in
    /// it. `keeps` stays until the list has run.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn shows(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, picture: Picture, apart: bool, keeps: &mut Keeps) -> Option<ID3D12Resource> {
        if !wanted() {
            (self.made, self.shown) = (None, None);
            self.own.let_go();
            return None;
        }
        let ready = self.ready(device);
        let Some((inputs, view)) = generate::take().filter(|_| ready).and_then(|i| i.view.map(|view| (i, view))) else {
            pose().missed_present();
            note(Now::NoFrame);
            return None;
        };
        if !apart {
            note(Now::Within);
            return None;
        }
        let to = foretold(&view, picture.size, inputs.consumed, inputs.said.reset, false)?;
        let shown = match self.shown.take().filter(|s| (s.1, s.2) == (picture.size, picture.format)) {
            Some(shown) => shown,
            None => match generate::texture(device, &generate::plain(picture.size, picture.format, D3D12_RESOURCE_FLAG_NONE)) {
                Ok(texture) => (texture, picture.size, picture.format),
                Err(why) => {
                    give_up(&why);
                    return None;
                }
            },
        };
        let texture = shown.0.clone();
        keeps.push(Box::new(texture.clone()));
        self.shown = Some(shown);
        self.turned(device, list, picture, &inputs, &view, &to, inputs.said.reset, &texture, keeps).then_some(texture)
    }

    /// The picture generated ones are to be made of, ours, turned in its place: what DLSS has to be told of it, if anything.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn before_generated(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList7,
        picture: Picture,
        inputs: &Inputs,
        view: &View,
        reset: bool,
        apart: bool,
        keeps: &mut Keeps,
    ) -> Option<Field> {
        if !wanted() || !self.ready(device) {
            return None;
        }
        let t = tuning();
        if !t.generated {
            note(Now::Aside);
            return None;
        }
        if t.field && self.refused == Some(picture.size) {
            note(Now::FieldRefused);
            return None;
        }
        let to = if apart {
            foretold(view, picture.size, inputs.consumed, reset, t.field)
        } else {
            note(Now::Within);
            None
        };
        if !t.field {
            if let Some(to) = to {
                self.turned(device, list, picture, inputs, view, &to, reset, picture.texture, keeps);
            }
            return None;
        }
        // (A field says that nothing was turned where nothing was, once there is one: else DLSS would go by the last.)
        if to.is_none() && self.field.is_none() {
            return None;
        }
        // The field comes first: a picture that was turned without a word of it would be wrong.
        let field = match self.said(device, list, picture.size, view, to.as_ref().map_or(view, |to| &to.view)) {
            Ok(field) => field,
            Err(why) => {
                tracing::warn!("Frame Warp: not with generated pictures of this size: {why}");
                self.refuses(picture.size);
                return None;
            }
        };
        keeps.push(Box::new(field.clone()));
        if let Some(to) = to
            && !self.turned(device, list, picture, inputs, view, &to, reset, picture.texture, keeps)
        {
            return self.said(device, list, picture.size, view, view).ok();
        }
        Some(field)
    }

    /// DLSS's pictures are made of one that cannot be turned.
    pub(super) fn aside() {
        if wanted() {
            note(Now::Aside);
        }
    }

    /// DLSS made nothing of a picture of this size with a field.
    pub(super) fn refuses(&mut self, size: [u32; 2]) {
        self.refused = Some(size);
        note(Now::FieldRefused);
    }

    /// Records the field of a turn.
    fn said(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, size: [u32; 2], drawn: &View, turned: &View) -> Result<Field, String> {
        const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;
        let half = size.map(|n| n.div_ceil(2));
        let words = field_words(drawn, turned, half).ok_or("the turn cannot be said")?;
        if self.fields.is_none() {
            // (It reads nothing; a table has at least one.)
            self.fields = Some(Pass::new(device, FIELD, FIELD_WORDS as u32, 1, 1)?);
        }
        if self.field.as_ref().is_none_or(|f| f.size != half) {
            self.field = Some(Field { texture: passes::texture(device, half, FORMAT)?, size: half });
            self.still.anew();
        }
        let (Some(pass), Some(field)) = (&mut self.fields, &self.field) else { return Err("no field".into()) };
        // (The last word: nothing is turned.)
        if self.still.holds(words[FIELD_WORDS - 1] != 0) {
            return Ok(field.clone());
        }
        // SAFETY: an open list of ours; the caller keeps the field until it has run.
        unsafe {
            turn(list, &[&field.texture], Lie::Home, Lie::Written);
            pass.run(device, list, &words, &[None], &[(&field.texture, FORMAT)], half.map(|n| n.div_ceil(8)));
            turn(list, &[&field.texture], Lie::Written, Lie::Home);
        }
        Ok(field.clone())
    }

    /// Records the turn of `picture` from `drawn` to `to`, into `into`, which has its size and format and is at home. Whether it did.
    #[allow(clippy::too_many_arguments)]
    fn turned(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList7,
        picture: Picture,
        inputs: &Inputs,
        drawn: &View,
        to: &Target,
        reset: bool,
        into: &ID3D12Resource,
        keeps: &mut Keeps,
    ) -> bool {
        let edge = if self.plain { 0 } else { tuning().edge };
        let nvidia = !inputs.consumed.first && nvidias();
        let done = if nvidia {
            self.recorded(device, list, picture, edge, inputs, drawn, &to.view, into, keeps)
        } else {
            self.own.record(device, list, picture, inputs, drawn, to, reset, into, keeps)
        };
        match done {
            Ok(()) => {
                note(Now::Turns);
                if BY_NVIDIA.swap(nvidia, Relaxed) != nvidia || TURNED.load(Relaxed) == 0 {
                    let by = if nvidia { format!("NVIDIA's library turns the pictures now, with {edge} pixels mirrored beside them") } else { "programs of our own turn the pictures now".into() };
                    tracing::info!("Frame Warp: {by}: this one of {:?} by {:.2}°", picture.size, f32::from_bits(DEGREES.load(Relaxed)));
                }
                TURNED.fetch_add(1, Relaxed);
                true
            }
            Err(why) if !nvidia => {
                give_up(&why);
                self.own.let_go();
                false
            }
            Err(why) if edge > 0 => {
                tracing::warn!("Frame Warp: without mirrored edges from here on: {why}");
                self.plain = true;
                self.made = None;
                false
            }
            Err(why) => {
                tracing::warn!("Frame Warp: by programs of our own from here on: {why}");
                WITHOUT_NVIDIA.store(true, Relaxed);
                self.made = None;
                false
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn recorded(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList7,
        picture: Picture,
        edge: u32,
        inputs: &Inputs,
        drawn: &View,
        to: &View,
        into: &ID3D12Resource,
        keeps: &mut Keeps,
    ) -> Result<(), String> {
        let from = &inputs.copies.depth;
        // SAFETY: a plain question.
        let desc = unsafe { from.GetDesc() };
        let layout = Layout::new(picture.size, picture.format, inputs.said.render, edge).ok_or("its size does not fit")?;
        if u64::from(layout.depth[0]) > desc.Width || layout.depth[1] > desc.Height {
            return Err("the depth is smaller than what was drawn".into());
        }
        if self.edges.is_none() {
            self.edges = Some(Pass::new(device, EDGES, 8, 2, 2)?);
        }
        if self.made.as_ref().is_none_or(|m| m.layout != layout) {
            let (whole, depth) = (layout.whole(), layout.whole_depth());
            self.made = Some(Arc::new(Made {
                layout,
                colour: passes::texture(device, whole, layout.format)?,
                depth: passes::texture(device, depth, DXGI_FORMAT_R32_FLOAT)?,
                output: passes::texture(device, whole, layout.format)?,
                feature: Feature::new(list, whole)?,
            }));
            tracing::info!("Frame Warp: the library's part is made for {layout:?}");
        }
        let (Some(pass), Some(made)) = (&mut self.edges, &self.made) else { return Err("nothing is made".into()) };
        keeps.push(Box::new((made.clone(), inputs.copies.clone())));
        let ours = [&made.colour, &made.depth];
        let engines = [picture.texture, from];
        let ([w, h], [dw, dh], [dx, dy]) = (layout.size, layout.depth, layout.depth_edge);
        let groups = [0, 1].map(|i| layout.whole()[i].max(layout.whole_depth()[i]).div_ceil(8));
        self.frames = self.frames.wrapping_add(1);
        // SAFETY: an open list of ours; the pictures are at home, and all that it names is kept until it has run.
        unsafe {
            turn(list, &engines, Lie::Home, Lie::Read);
            turn(list, &ours, Lie::Home, Lie::Written);
            pass.run(
                device,
                list,
                &[w, h, dw, dh, edge, edge, dx, dy],
                &[Some((picture.texture, picture.format)), Some((from, passes::plain(desc.Format)))],
                &[(&made.colour, layout.format), (&made.depth, DXGI_FORMAT_R32_FLOAT)],
                groups,
            );
            turn(list, &engines, Lie::Read, Lie::Home);
            turn(list, &ours, Lie::Written, Lie::Read);
            turn(list, &[&made.output], Lie::Home, Lie::Written);
        }
        let said = made.evaluate(list, inputs.said.inverted, &layout.camera(drawn), &layout.camera(to), self.frames);
        // SAFETY: as above. The part of the output that is copied lies in it, and is as large as `into`.
        unsafe {
            turn(list, &[&made.output], Lie::Written, Lie::Home);
            turn(list, &ours, Lie::Read, Lie::Home);
            if !well(said) {
                return Err(format!("the library refuses a picture ({said:#x})"));
            }
            turn(list, &[into], Lie::Home, Lie::CopiedInto);
            part(list, &made.output, into, layout.size, edge);
            turn(list, &[into], Lie::CopiedInto, Lie::Home);
        }
        Ok(())
    }
}

impl Made {
    /// Records the library's turn; its answer.
    fn evaluate(&self, list: &ID3D12GraphicsCommandList7, inverted: bool, drawn: &View, to: &View, frame: u32) -> u32 {
        const NOT_THERE: u32 = 0xbad0_0000;
        let Some(ngx) = NGX.get() else { return NOT_THERE };
        let map = Map(self.feature.params as *mut Params);
        let _one = held(&ONE);
        for (name, texture) in [(c"Latewarp.HudlessColor", &self.colour), (c"Depth", &self.depth), (c"Output", &self.output)] {
            map.resource(name, texture.as_raw());
        }
        for name in [c"Latewarp.Backbuffer", c"Latewarp.UIColorAlpha", c"MotionVectors", c"Latewarp.NoWarpMask", c"Latewarp.MatrixBuffer"] {
            map.resource(name, std::ptr::null_mut());
        }
        let matrices = [&to.from_world, &to.to_clip, &drawn.from_world, &drawn.to_clip].map(floats);
        let names = [c"Latewarp.WorldToViewMatrix", c"Latewarp.ViewToClipMatrix", c"Latewarp.PrevRenderedWorldToViewMatrix", c"Latewarp.PrevRenderedViewToClipMatrix"];
        names.iter().zip(&matrices).for_each(|(name, matrix)| map.pointer(name, matrix.as_ptr().cast()));
        let (whole, depth) = (self.layout.whole(), self.layout.whole_depth());
        for (name, [w, h]) in [("Latewarp.HudlessColor", whole), ("Latewarp.Output", whole), ("Latewarp.Depth", depth)] {
            for (part, value) in [("Base.X", 0), ("Base.Y", 0), ("Width", w), ("Height", h)] {
                let name = CString::new(format!("{name}.Subrect.{part}")).expect("a text without an end in it");
                map.u32(&name, value);
            }
        }
        map.i32(c"Latewarp.DepthInverted", inverted.into());
        map.i32(c"Latewarp.IsRenderedFrame", 0);
        for (name, value) in [(c"Latewarp.EvalFlags", 0), (c"Latewarp.UsePremultiplyUIAlpha", 0), (c"Latewarp.FrameID", frame)] {
            map.u32(name, value);
        }
        // SAFETY: an open list of ours; the feature and the textures are kept until it has run, and the matrices live until the call returns.
        unsafe { (ngx.evaluate)(list.as_raw(), self.feature.handle as *const c_void, map.0, std::ptr::null()) }
    }
}

fn give_up(why: &str) {
    if !GAVE_UP.swap(true, Relaxed) {
        tracing::warn!("Frame Warp: off until the next start: {why}");
    }
}

#[cfg(test)]
#[path = "warp_tests.rs"]
pub(super) mod tests;
