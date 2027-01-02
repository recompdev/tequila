//! The screen: what the engine shows goes into the buffer its window shows next (`docs/PC_RENDER.md`, "Present").
//!
//! The engine presents its picture and, in most modes, a second one over it: the interface, in a size of its own, its colours multiplied by how
//! much they cover. The console's display lays one over the other. Here a draw does, straight into the swap chain's buffer, when the engine's
//! thread that feeds the queues comes to the present: what drew the pictures is on its way by then, on the same queue, and it is certain which
//! buffer is next.
//!
//! Over both lie the panels of ours that are open ([`crate::panels`]): the draw reads their texels from ordinary memory, as they were painted.
//!
//! The window is the engine's own ([`crate::system`] makes it); [`frames`] counts what it shows, and [`pictures`] of it are for whoever asks.
use std::collections::BTreeMap;
use std::mem::ManuallyDrop;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{BOOL, Interface};

use super::canvas::{self, Canvas};
use super::dlss_inputs::screen_opt2;
use super::laid::Wanted;
use super::overlap;
use super::slow::{self, On};
use super::submit::{Submission, lock};
use super::textures::{Tex, Textures};
use super::{frames, generate, hdr, pictures, reflex, refresh, streamline, tickhold, vblanks, warp, xefg};
use crate::d3d::err;
use crate::panels::Pane;
use crate::system::{self, window};
use crate::title::get;

#[path = "screen_generated.rs"]
mod generated;
use generated::{Engines, Generated};
#[path = "screen_over.rs"]
mod over;
#[path = "screen_streamline.rs"]
mod through;
use through::{Record, Through, Turn};

/// Buffers of the window: one is on the screen, one waits for it, one is drawn into (four with frame generation or MFG unlocker). (`LARP_SWAP_BUFFERS`: 2 to 4, as in Tequila;
/// `LARP_SWAPCHAIN_BUFFERS`, VK's name for it, says the same.)
fn buffers() -> u32 {
    static COUNT: OnceLock<u32> = OnceLock::new();
    *COUNT.get_or_init(|| {
        let fg_ready = super::generate::asked().0 > 0 || super::unlock::loaded();
        buffers_for(buffers_said().as_deref(), fg_ready)
    })
}

fn buffers_said() -> Option<String> {
    ["LARP_SWAP_BUFFERS", "LARP_SWAPCHAIN_BUFFERS"].into_iter().find_map(|name| std::env::var(name).ok())
}

/// Buffers of a window that is Streamline's. While DLSS's pictures are asked for as many as Streamline is to have: two, by which an RTX 50's flip metering
/// engages. Without them there is nothing to meter, and with two the engine's queue, on which this window presents, may stand until the screen lets go of
/// the other one: then it is made with a third, as every other window is (VK v0.9.0's triple buffering, GPL-3.0-or-later, which leaves Streamline's at two).
/// `LARP_PC_SL_TRIPLE=0`: two at all times. Who names a number with `LARP_SL_BUFFERS` always has that.
fn proxied_buffers(dlss: bool) -> u32 {
    static RESTING: OnceLock<u32> = OnceLock::new();
    let making = streamline::buffers();
    if dlss {
        return making;
    }
    *RESTING.get_or_init(|| {
        let named = std::env::var("LARP_SL_BUFFERS").is_ok_and(|v| v.trim().parse::<u32>().is_ok());
        resting_buffers(making, named, buffers_said().as_deref(), super::dlss_inputs::says("LARP_PC_SL_TRIPLE"))
    })
}

fn resting_buffers(making: u32, named: bool, said: Option<&str>, triple: bool) -> u32 {
    if named || !triple { making } else { buffers_for(said, false) }
}

fn buffers_for(said: Option<&str>, fg_ready: bool) -> u32 {
    said.and_then(|v| v.trim().parse::<i64>().ok()).map_or(if fg_ready { 4 } else { 3 }, |n| n.clamp(2, 4) as u32)
}

#[cfg(test)]
fn buffers_asked(said: Option<&str>) -> u32 {
    buffers_for(said, false)
}

/// Presents the card may not be through with. The next one waits.
const IN_THE_AIR: usize = 8;
const CORNER: &[u8] = include_bytes!("../../shaders/screen_corner.dxil");
/// For what has the interface in it: it finds where the radar and what stands on it begin.
const LAID_CORNER: &[u8] = include_bytes!("../../shaders/screen_laid_corner.dxil");
const TEXEL_WORDS: usize = 23;
const TEXEL: &[u8] = include_bytes!("../../shaders/screen_texel.dxil");
const PANE: &[u8] = include_bytes!("../../shaders/screen_pane.dxil");

#[cfg(test)]
thread_local! {
    // Actual calls on this thread, independent of other tests using the same device.
    static PRESENT_CREATIONS: std::cell::Cell<(u32, u32)> = const { std::cell::Cell::new((0, 0)) };
    // Fail once before entering the driver so the next draw can retry normally.
    static FAIL_NEXT_PIPELINE: std::cell::Cell<Option<Draw>> = const { std::cell::Cell::new(None) };
    static FAIL_NEXT_UPLOAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_NEXT_READBACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static FAIL_NEXT_PRESENT_CLOSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// One of the pictures of a present, as the engine describes it. (Each covers the whole screen: it asks for nothing else.)
#[repr(C)]
pub(crate) struct Plane {
    token: u64,
    count: u32,
    resources: *const usize,
    part: [usize; 2],
    colours: u32,
    rest: [u32; 7],
}
const _: () = assert!(size_of::<Plane>() == 72);
/// The colours of a picture for a screen in HDR (`DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020`).
const BRIGHT: u32 = 12;

/// Somebody who wants to have what the window shows.
pub(crate) trait Shots: Send {
    fn wants(&self, frame: u64) -> bool;
    /// Whether this capture is a Photo Mode photo and must exclude Tequila overlay panes.
    fn photo(&self, _frame: u64) -> bool {
        false
    }
    fn take(&self, frame: u64, shot: Shot);
    /// Whether that frame is shown without our panels, so that the picture of it has none.
    fn bare(&self, _frame: u64) -> bool {
        false
    }
}

/// What the window showed.
pub(crate) struct Shot {
    pub(crate) size: [u32; 2],
    pub(crate) format: DXGI_FORMAT,
    /// From one row to the next.
    pub(crate) pitch: usize,
    pub(crate) rows: Vec<u8>,
    /// As [`Laid::white`].
    pub(crate) white: f32,
}

pub(crate) struct Screen(Arc<Mutex<State>>);

struct State {
    _antilag: Option<Arc<super::antilag::Driver>>,
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
    /// The one the window's buffers belong to, if that is not the engine's: a present waits for all that its queue was given before, and with pictures
    /// between the engine's that is a good part of the next frame. From Tequila's `crates/larp-gpu/src/present_queue.rs` (GPL-3.0-or-later).
    presents: Option<ID3D12CommandQueue>,
    /// Whether there should be one.
    apart: fn() -> bool,
    /// Whose queue the window's buffers were made for, and the one for the end of a frame, where that is another.
    whose: Whose,
    ends: Option<ID3D12CommandQueue>,
    /// The one neural rendering and DLSS's generated pictures are made on while the engine draws its next frame ([`generated`]), once there is any.
    beside: Option<ID3D12CommandQueue>,
    textures: Arc<Textures>,
    shots: Box<dyn Shots>,
    /// The window for pictures of a size, once there is one.
    window: fn([u32; 2]) -> Option<usize>,
    /// What of ours lies over a picture of a size.
    over: fn([u32; 2]) -> Vec<Arc<Pane>>,
    sheets: Sheets,
    pass: Pass,
    air: Air,
    chain: Option<Chain>,
    /// Whose turn it is with the window's buffers and its queue: from the choice of a buffer to the end of its present, which need not keep the rest
    /// waiting ([`generated`]). Taken only by who has the lock of all this; let go without it.
    turn: Arc<Mutex<()>>,
    generated: Generated,
    /// How large the window is inside.
    inside: Option<[u32; 2]>,
    warp: warp::Warp,
    /// The window is gone, and the run ends.
    lost: bool,
    shown: u64,
    covered: u64,
    microseconds: u64,
    whys: BTreeMap<String, u64>,
}

impl Screen {
    /// `queue`: the one the engine's graphics lists run on.
    pub(crate) fn new(
        device: &ID3D12Device,
        queue: ID3D12CommandQueue,
        textures: Arc<Textures>,
        shots: Box<dyn Shots>,
        window: fn([u32; 2]) -> Option<usize>,
        over: fn([u32; 2]) -> Vec<Arc<Pane>>,
    ) -> Result<Screen, String> {
        Ok(Screen(Arc::new(Mutex::new(State {
            device: device.clone(),
            queue,
            presents: None,
            apart: presents_apart,
            whose: Whose::Engines,
            ends: None,
            beside: None,
            textures,
            shots,
            window,
            over,
            sheets: Sheets::default(),
            pass: Pass::new(device)?,
            _antilag: super::antilag::attach(device),
            air: Air::new(device)?,
            chain: None,
            turn: Arc::default(),
            generated: Generated::default(),
            inside: None,
            warp: warp::Warp::default(),
            lost: false,
            shown: 0,
            covered: 0,
            microseconds: 0,
            whys: BTreeMap::new(),
        }))))
    }

    /// The engine shows a frame of `count` pictures.
    ///
    /// # Safety
    /// So many of them are at `first`, as the engine describes them. What draws them was given to the queue.
    #[cfg(test)]
    pub(crate) unsafe fn show(&self, count: u32, first: *const Plane) {
        // SAFETY: the caller's.
        unsafe { self.show_behind(count, first, None) };
    }

    /// The same behind what `lists` gave the card's queues. (Its end may run beside the next frame: [`overlap`].)
    ///
    /// # Safety
    /// As [`Self::show`].
    pub(crate) unsafe fn show_behind(&self, count: u32, first: *const Plane, lists: Option<&Submission>) {
        let asked = Instant::now();
        let behind = lock(&self.0).waits_for_the_card();
        if let Some((fence, n)) = behind {
            // (Without the window's lock: the last frame's pictures are shown meanwhile. Without an event the call itself waits, and a card that is gone ends it.)
            // SAFETY: a fence of ours.
            let _ = unsafe { fence.SetEventOnCompletion(n, Default::default()) };
        }
        let mut s = lock(&self.0);
        let began = Instant::now();
        slow::spent(On::Window, began - asked);
        super::dlss::sync_frame_client();
        if s.lost || count == 0 || first.is_null() {
            return;
        }
        // SAFETY: the caller's.
        let done = s.show(unsafe { std::slice::from_raw_parts(first, count as usize) }, lists);
        slow::screen(began.elapsed(), matches!(done, Ok(true)), frames::shown);
        s.has_pacer(&self.0);
        s.microseconds += began.elapsed().as_micros() as u64;
        if let Err(why) = done {
            super::neural::not_run();
            // (A device that is gone does not come back.)
            // SAFETY: a plain query.
            if unsafe { s.device.GetDeviceRemovedReason() }.is_err() {
                super::crash::ended(&s.device, &format!("a present: {why}"));
            }
            note(&mut s.whys, why);
        }
    }

    pub(crate) fn line(&self) -> String {
        let s = lock(&self.0);
        let chain = s.chain.as_ref().map_or("no window yet".into(), |c| {
            let white = if c.bright { format!(", in HDR with white at {} nits", c.white()) } else { String::new() };
            format!("{}x{} of format {}{}{white}", c.size[0], c.size[1], c.format.0, if c.tears && refresh::interval() == 0 { ", not held by the screen's refresh" } else { "" })
        });
        format!(
            "screen: {} frames shown, {} with something laid over the picture ({chain}); {:.1} ms in that; {} lists; not shown: {:?}{}",
            s.shown,
            s.covered,
            s.microseconds as f64 / 1000.0,
            s.air.all.len() + s.air.beside.len(),
            s.whys,
            Some(hdr::status()).filter(|t| !t.is_empty()).map(|t| format!("; HDR: {t}")).unwrap_or_default()
        )
    }
}

/// Something was not shown. The log has it once.
fn note(whys: &mut BTreeMap<String, u64>, why: String) {
    if !whys.contains_key(&why) {
        tracing::warn!("PC renderer: not shown: {why}");
    }
    *whys.entry(why).or_default() += 1;
}

/// The formats a window shows, without what they say of how colours are kept: what the display is given is what lies in the texture.
fn shown_as(format: u32) -> Option<DXGI_FORMAT> {
    Some(match format {
        27..=29 => DXGI_FORMAT_R8G8B8A8_UNORM,
        87 | 90 | 91 => DXGI_FORMAT_B8G8R8A8_UNORM,
        23 | 24 => DXGI_FORMAT_R10G10B10A2_UNORM,
        9 | 10 => DXGI_FORMAT_R16G16B16A16_FLOAT,
        _ => return None,
    })
}

// Nerr / beef-71 f3080e5 (GPL-3.0-or-later). The borderless window already handles its own bars.
// Keep the swapchain, motion inputs and picture the same size, including during creation and resize.
fn present_canvas(picture: [u32; 2], meant: [u32; 2], inside: Option<[u32; 2]>, generated_borderless: bool) -> Canvas {
    if generated_borderless { Canvas::of(picture, None) } else { Canvas::of(meant, inside) }
}

fn borderless() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GWL_STYLE, GetWindowLongPtrW, WS_POPUP};
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_FG_BORDERLESS")) && window::handle().is_some_and(|hwnd| {
        // SAFETY: read the current style of the engine's window (a popup while it covers its screen).
        unsafe { GetWindowLongPtrW(hwnd as _, GWL_STYLE) as u32 & WS_POPUP != 0 }
    })
}

/// `LARP_PRESENT_QUEUE`: the window has a queue of its own (`0`: never); else with generated pictures, with neural rendering beside the
/// engine's frame, where the end of a frame runs beside the next one, and on cards with less than 10 GB. (Not for Frame Warp alone: what it goes by is taken when its list is recorded, and the engine's
/// queue, which else waits for the window's before each frame, stands still 0.2 ms less.)
fn presents_apart() -> bool {
    static SAID: OnceLock<Option<bool>> = OnceLock::new();
    let said = SAID.get_or_init(|| {
        let said = std::env::var("LARP_PRESENT_QUEUE").ok().map(|v| v.trim().to_ascii_lowercase()).filter(|v| !v.is_empty());
        said.map(|v| !matches!(v.as_str(), "0" | "off" | "false" | "no"))
    });
    // (Asked for, not made now: in films there may be none, and the window is not to change with each of them.)
    said.unwrap_or_else(|| {
        super::generate::asked().0 > 0
            || generated::beside() && super::neural::asked()
            || overlap::wanted()
            || super::card::get().is_some_and(|c| c.memory < 10 << 30)
    })
}

/// Whether what is generated, and neural rendering, are made beside the engine's next frame.
pub(super) fn makes_beside() -> bool {
    generated::beside()
}

/// In whose hands the window's buffers are: who has made them, and shows more than the pictures it is given.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Hands {
    Windows,
    /// Intel's frame generation, for so many pictures to a frame.
    Intels(u32),
    /// NVIDIA's Streamline ([`through`]).
    Streamlines,
}

/// DXGI or an overlay can still hold the retired HWND chain briefly. Retry with a fresh
/// factory before giving up on Streamline. If neither path works, let the next frame try again.
fn make_chain<T>(hands: Hands, mut make: impl FnMut(Hands) -> Result<T, String>, leave: impl FnOnce(&str)) -> Result<T, String> {
    match make(hands) {
        Err(_) if matches!(hands, Hands::Intels(_)) => make(Hands::Windows),
        Err(why) if hands == Hands::Streamlines => {
            tracing::warn!("Streamline: retrying creation of the window's buffers ({why})");
            std::thread::sleep(std::time::Duration::from_millis(1));
            make(hands).or_else(|again| {
                let ordinary = make(Hands::Windows).map_err(|other| format!("Streamline retry failed ({again}), Windows buffers failed ({other})"))?;
                leave(&format!("the window has no buffers through Streamline after retry ({again})"));
                Ok(ordinary)
            })
        }
        made => made,
    }
}

/// The queue the window's buffers belong to.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Whose {
    Engines,
    /// The one for the end of a frame that runs beside the next one ([`overlap`]): the window's list is the last of it.
    Ends,
    /// One of its own. With pictures between the engine's: they are shown when their time has come, and the end of a frame is not to wait for that.
    Own,
}

impl Whose {
    /// `apart`: not the engine's. `more`: there is more to show than the engine's pictures.
    fn is_to_be(apart: bool, more: bool) -> Whose {
        match (apart, more) {
            (false, _) => Whose::Engines,
            (true, false) if overlap::wanted() => Whose::Ends,
            _ => Whose::Own,
        }
    }
}

/// A queue for the window that goes before the engine's.
fn quick(device: &ID3D12Device, whose: Whose) -> Option<ID3D12CommandQueue> {
    if whose == Whose::Ends && let Some(queue) = overlap::queue(device) {
        tracing::info!("PC renderer: the window has a queue of its own, with the end of each frame");
        return Some(queue);
    }
    let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, Priority: D3D12_COMMAND_QUEUE_PRIORITY_HIGH.0, ..Default::default() };
    // SAFETY: a plain creation.
    let queue = unsafe { device.CreateCommandQueue(&desc) };
    match &queue {
        Ok(_) => tracing::info!("PC renderer: the window has a queue of its own"),
        Err(e) => tracing::warn!("PC renderer: the window has no queue of its own: {e}"),
    }
    queue.ok()
}

impl State {
    /// Whose queue the window's lists go to.
    fn windows(&self) -> By {
        if self.presents.is_some() { By::Window } else { By::Engine }
    }

    fn settle(&mut self) -> Result<(), String> {
        self.air.settle([Some(&self.queue), self.presents.as_ref(), self.beside.as_ref(), self.ends.as_ref()])
    }

    /// Discard an interrupted recording before any new work or change of swap chain.
    fn recover_present(&mut self) -> Result<(), String> {
        let abandoned = self.air.discard_recording(&self.device)?;
        self.sheets.recover(abandoned);
        Ok(())
    }

    /// Whether a frame was handed over, including one handed to the generator.
    fn show(&mut self, planes: &[Plane], lists: Option<&Submission>) -> Result<bool, String> {
        self.recover_present()?;
        let frame = frames::so_far() + 1;
        let turn = self.turn.clone();
        // The picture is the one for a bright screen, if there is one (it comes second then); else the first.
        let under = planes.iter().position(|p| p.colours == BRIGHT).unwrap_or(0);
        let texture = |p: &Plane| -> Result<(Arc<Tex>, DXGI_FORMAT), String> {
            if p.count == 0 || p.resources.is_null() {
                return Err("a present without a picture".into());
            }
            // SAFETY: the engine's array of as many resources.
            let object = unsafe { get::<usize>(p.resources as usize) };
            let tex = self.textures.get(object).ok_or("nothing was drawn into its picture")?;
            // (The back buffers and the interface's plane are never given back as idle.)
            tex.presented.store(true, std::sync::atomic::Ordering::Relaxed);
            let format = shown_as(tex.format).ok_or_else(|| format!("no window shows format {}", tex.format))?;
            Ok((tex, format))
        };
        let (picture, format) = texture(&planes[under])?;
        // (More than one over the picture never comes. None is laid there for the trainer, and while the free camera is out: `scene/hud.rs`.)
        let over = planes.iter().enumerate().find(|&(i, _)| i != under && !crate::trainer::interface_hidden() && !crate::scene::hud::hidden()).map(|(_, p)| texture(p).map(|(t, f)| (t, f, p.colours == BRIGHT))).transpose()?;
        // (Also when nobody is to see it.)
        let apart = planes.len() > 1;
        let size = [picture.title.width as u32, picture.title.height];
        super::parts::shows(size);
        let shown = hdr::buffers(format);
        // (While it is put away, a window has no size: it keeps the one it had.)
        self.inside = window::inside().or(self.inside);
        let meant = canvas::meant_for(size);
        let picture_is = size;
        // A menu change during a present belongs to the next one. The proxy and the
        // ordinary generators must never both take the same frame.
        let request = generate::asked();
        let intel = generate::intel_chain(request, || xefg::why_not().is_none());
        let dlss = request.0 > 0 && request.1 == generate::Generator::Dlss;
        let proxied = !intel && streamline::takes_window(dlss, request.0 > 0 && request.1 == generate::Generator::Fsr);
        // A cutscene pause (Ok(0)) keeps the same chain. An unavailable generator leaves the ordinary canvas alone.
        let fit = request.0 != 0 && borderless() && (intel || dlss && proxied || generate::wanted_by(request).is_ok());
        let canvas = present_canvas(picture_is, meant, self.inside, fit);
        let size = canvas.size;
        let hands = match (intel, proxied) {
            (true, _) => Hands::Intels(request.0),
            (_, true) => Hands::Streamlines,
            _ => Hands::Windows,
        };
        // Streamline's VALID_UNTIL_PRESENT tags require generate::copied, the window list,
        // and Present to run before the next frame's writes. With overlap on Streamline,
        // cards[LAST] hosts the swapchain and defers lists.is_over(reads) until after Present.
        let wanted = if hands == Hands::Streamlines && overlap::with_streamline() && overlap::wanted() && !super::neural::asked() {
            Whose::Ends
        } else {
            Whose::is_to_be((self.apart)() && hands == Hands::Windows, request.0 > 0 || super::neural::asked())
        };
        let another = |c: &Chain| c.intel.is_some() != intel || c.streamline.is_some() != proxied || c.too_many(dlss) || intel && (c.size, c.format) != (size, shown);
        // The frame's end stays beside the next frame, unless the window changes.
        let resize = |c: &Chain| (c.size, c.format) != (size, shown) || c.targets.len() != c.count as usize;
        let as_ever = self.chain.as_ref().is_some_and(|c| wanted == self.whose && !another(c) && !resize(c));
        let mut ended = lists.filter(|l| l.at_the_end());
        if !(as_ever && overlap::ready() && !intel) {
            ended.take().inspect(|l| l.goes_on());
        }
        if self.chain.as_ref().is_some_and(|c| wanted != self.whose || another(c)) {
            // (Buffers stay with the queue they were made for.)
            self.catch_up()?;
            let _its = lock(&turn);
            self.settle()?;
            // Switching FG off and back on can move presents to a different queue.
            // These fences belong to the old queue, which has already drained.
            self.generated.forget_completed_reads();
            if let Some(chain) = self.chain.take() {
                let leaving = chain.intel.is_some() && !intel || chain.streamline.is_some() && !proxied;
                chain.retire();
                if leaving {
                    generate::let_go();
                }
            }
        }
        let window = match &self.chain {
            Some(chain) => chain.window,
            None => {
                let window = (self.window)(meant).ok_or("there is no window")?;
                window::shows(meant);
                self.whose = wanted;
                self.presents = if wanted == Whose::Engines { None } else { quick(&self.device, wanted) };
                self.ends = overlap::queue(&self.device).filter(|q| self.presents.as_ref() != Some(q));
                let queue = self.presents.as_ref().unwrap_or(&self.queue);
                // Before a proxy takes the window. A failure here is not a reason to abandon Streamline.
                if let Err(why) = self.pass.prewarm(&self.device, shown, &mut self.sheets) {
                    tracing::warn!(why, "PC renderer: overlay prewarm failed; falling back to lazy init");
                }
                let make = |owner| Chain::new(&self.device, queue, window, size, shown, owner, dlss);
                if hands != Hands::Windows {
                    crate::settings::trial_begin(crate::settings::trials::Group::FrameGen);
                    if let Some(card) = super::card::get() {
                        super::driver_profile::recheck_driver_fg_multiplier_now(card.vendor, &card.device, generate::asked().0 > 0);
                    }
                }
                self.chain = Some(make_chain(hands, make, streamline::leave)?);
                window
            }
        };
        overlap::is_ready(match self.whose {
            Whose::Engines => false,
            Whose::Ends => self.presents.is_some() && self.presents == overlap::queue(&self.device),
            Whose::Own => self.ends.is_some() && self.makes_beside(request),
        });
        if !window::lives(window) {
            self.lost = true;
            system::end("its window is gone");
            return Ok(false);
        }
        self.generated.worked = None;
        if as_ever && self.overlaps(request) { self.goes_on_showing()? } else { self.catch_up()? }
        let window_queue = self.windows();
        let chain = self.chain.as_mut().ok_or("there is no window")?;
        if resize(chain) {
            let _its = lock(&turn);
            self.air.settle([Some(&self.queue), self.presents.as_ref(), self.beside.as_ref(), self.ends.as_ref()])?;
            window::shows(meant);
            chain.change(&self.device, size, shown, &mut self.pass, &mut self.sheets)?;
        }
        if let Some(through) = chain.streamline.as_mut().filter(|t| t.is_news(dlss)) {
            if dlss {
                crate::settings::trial_begin(crate::settings::trials::Group::FrameGen);
                if let Some(card) = super::card::get() {
                    super::driver_profile::recheck_driver_fg_multiplier_now(card.vendor, &card.device, generate::asked().0 > 0);
                }
            }
            let _its = lock(&turn);
            through.asked(dlss);
        }
        let panes = match (&mut chain.streamline, &self.sheets.growth) {
            _ if self.shots.bare(frame) => Vec::new(),
            (Some(through), Some(growth)) => {
                // Follow the queue that actually presents (By::Window when Streamline uses Whose::Ends).
                match through.panels.ready(&mut self.sheets.all, growth, self.air.done(window_queue), || (self.over)(size)) {
                    Ok(panes) => panes,
                    Err(why) => {
                        // Let the normal device-lost handling report a removed device. If
                        // only the upload failed, keep showing the last complete set.
                        // SAFETY: a plain query on the screen's device.
                        if unsafe { self.device.GetDeviceRemovedReason() }.is_err() {
                            return Err(why);
                        }
                        note(&mut self.whys, format!("a panel: {why}"));
                        through.panels.shown.clone()
                    }
                }
            }
            _ => (self.over)(size),
        };
        let engines = Engines { picture: &picture, bright: planes[under].colours == BRIGHT, over: over.as_ref(), apart, size: picture_is, canvas, format, panes: &panes };
        let looked = self.shots.wants(frame);
        let made = self.generates(&engines, looked, request, &mut ended)?;
        if !made {
            // (This one is shown as it is, behind all of the last.)
            self.catch_up()?;
        }
        if made || self.whose == Whose::Own {
            // (Nothing was made of it beside the next frame.)
            ended.take().inspect(|l| l.goes_on());
        }
        if made {
            self.shown += 1;
            self.covered += u64::from(over.is_some());
            return Ok(true);
        }
        if !self.air.beside.is_empty() && super::dlss_inputs::vram_trim() {
            self.generated.trim_idle(super::card::short());
        }
        let _its = lock(&turn);
        self.waits_for_what_it_shows()?;
        let whose = self.windows();
        let chain = self.chain.as_mut().ok_or("there is no window")?;
        let n = self.air.open(&self.device)?;
        let done = self.air.done(whose);
        let flight = &mut self.air.all[n];
        let list = flight.list.clone();
        // SAFETY: a plain query.
        let turn = unsafe { chain.swap.GetCurrentBackBufferIndex() } as usize;
        let (buffer, view) = chain.targets.get(turn).ok_or("the window has a buffer nobody named")?;
        let mut told = match &mut chain.streamline {
            Some(through) if dlss => Some(through.begins(request, looked, chain.window)),
            _ => None,
        };
        // SAFETY: an open list of ours; the buffer, the pictures (kept with the list) and the panels' sheets live until it has run.
        let read = unsafe {
            let bright = planes[under].colours == BRIGHT;
            // (These two take it in `COMMON` alone. The window's own passes read it at home.)
            let opened = super::neural::asked() || warp::wanted();
            if opened {
                super::layouts::lay_open(&list, &picture, true);
            }
            // (Before the interface and the panels come over it.)
            let worked = match self.generated.worked.take() {
                Some(worked) => {
                    hold(&mut flight.holds.worked, &mut flight.keeps, worked.0.clone());
                    Some(worked)
                }
                None => super::neural::over(&self.device, &list, &picture.resource, bright.then(hdr::first_white), None, &mut flight.keeps),
            };
            let (texture, format_of_it) = worked.as_ref().map_or((&picture.resource, format), |(t, f)| (t, *f));
            let white = chain.white();
            let ui = over.as_ref().map(|(t, f, bright)| Part { texture: &t.resource, format: *f, bright: *bright });
            let turned = match (&mut chain.streamline, &mut told) {
                (Some(through), Some(told)) if told.tells() => {
                    let picture = Part { texture, format: format_of_it, bright };
                    let (device, pass, warp, keeps, holds) = (&self.device, &mut self.pass, &mut self.warp, &mut flight.keeps, &mut flight.holds);
                    through.records(told, Record {
                        device, list: &list, n, pass, warp, picture, size: picture_is, canvas, format: shown, white, apart, keeps, holds,
                        ui, panes: &panes, sheets: &mut self.sheets, done,
                    })
                }
                _ if self.generated.on() || chain.intel.is_some() => None,
                _ => self.warp.shows(&self.device, &list, warp::Picture { texture, size: picture_is, format: format_of_it }, apart, &mut flight.keeps),
            };
            if opened {
                super::layouts::lay_open(&list, &picture, false);
            }
            if let Some(Intel { proxy, bare }) = &mut chain.intel {
                // (Drawn as the window's buffer is, so that the two differ in nothing but what lies over the picture.)
                let laid = Laid { under: Part { texture, format: format_of_it, bright }, over: None, white, shines: None };
                barrier(&list, &bare.0, Use::Home, Use::Target);
                let drawn = self.pass.draw(&self.device, &list, (n + IN_THE_AIR) as u32, bare.1, canvas, picture_is, shown, &laid);
                barrier(&list, &bare.0, Use::Target, Use::Home);
                let kept = generate::take();
                // (With black beside the picture the movements would not lie where the window has them.)
                let of = kept.as_ref().filter(|k| k.moves && drawn.is_ok() && canvas.at == [0; 2]).and_then(xefg::Frame::of);
                let many = generate::wanted_by(request).unwrap_or(0);
                proxy.frame(&list, &bare.0, size, many, of.filter(|_| many > 0));
                hold(&mut flight.holds.bare, &mut flight.keeps, bare.0.clone());
                if let Some(kept) = kept {
                    hold(&mut flight.holds.copies, &mut flight.keeps, kept.copies);
                }
            }
            barrier(&list, buffer, Use::Shown, Use::Target);
            let laid = Laid {
                under: Part { texture: turned.as_ref().unwrap_or(texture), format: format_of_it, bright },
                over: ui,
                white,
                shines: hdr::laid_as_light(chain.bright),
            };
            self.pass.draw(&self.device, &list, n as u32, *view, canvas, picture_is, shown, &laid)?;
            let want_shot = self.shots.wants(frame);
            let clean_photo = want_shot && self.shots.photo(frame);
            let mut now = Use::Target;
            let mut read = None;
            if clean_photo {
                barrier(&list, buffer, now, Use::CopiedFrom);
                now = Use::CopiedFrom;
                read = Some(read_back(&self.device, &list, buffer)?);
                if !panes.is_empty() {
                    barrier(&list, buffer, now, Use::Target);
                    now = Use::Target;
                }
            }
            for pane in &panes {
                let sheet = Sheet::of(&mut self.sheets, &self.device, pane, done);
                let laid = sheet.and_then(|at| self.pass.lay(&self.device, &list, shown, pane, at, chain.white()));
                // (The picture is shown without it, then.)
                if let Err(why) = laid {
                    note(&mut self.whys, format!("a panel: {why}"));
                }
            }
            if want_shot && !clean_photo {
                barrier(&list, buffer, now, Use::CopiedFrom);
                now = Use::CopiedFrom;
                read = Some(read_back(&self.device, &list, buffer)?);
            }
            barrier(&list, buffer, now, Use::Shown);
            read
        };
        let ids = [picture.id, over.as_ref().map_or(0, |(t, ..)| t.id)];
        let reads = &ids[..1 + usize::from(over.is_some())];
        flight.pictures.push(picture);
        self.covered += u64::from(over.is_some());
        flight.pictures.extend(over.map(|(t, ..)| t));
        let sent = Instant::now();
        let is_ended = ended.is_some();
        let mut deferred_end = None;
        match (&self.presents, ended) {
            (None, _) => {
                self.air.after(&self.queue, By::Beside)?;
                self.air.fly(n, &self.queue, By::Engine)?;
            }
            (Some(presents), Some(lists)) => {
                self.air.after(presents, By::Beside)?;
                self.air.fly(n, presents, By::Window)?;
                if chain.streamline.is_some() {
                    deferred_end = Some(lists);
                } else {
                    lists.is_over(reads);
                }
            }
            (Some(presents), None) => {
                // The engine's picture is finished before this reads it, and what the engine draws next comes behind this. (Neural rendering goes from
                // one queue to the other here, with what it knows of the frames before.)
                self.air.after_engine(&self.queue, presents)?;
                self.air.after(presents, By::Beside)?;
                self.air.fly(n, presents, By::Window)?;
                self.air.after(&self.queue, By::Window)?;
            }
        }
        self.generated.plain = self.air.last[whose as usize];
        // (What may stand without work is the engine's queue: it is through with this frame where the end of it began.)
        let number = if is_ended { tickhold::last() } else { tickhold::sent(&self.queue, sent) };
        self.sheets.sent(self.air.n);
        if let Some((bytes, footprint)) = read {
            self.air.settle([Some(&self.queue), self.presents.as_ref(), self.beside.as_ref(), self.ends.as_ref()])?;
            let shot = Shot { size, format: shown, pitch: footprint.RowPitch as usize, rows: mapped(&bytes)?, white: chain.white() };
            self.shots.take(frame, shot);
        }
        if let Some(through) = &mut chain.streamline {
            through.asks(told.as_mut());
        }
        super::antilag::rendered();
        super::input_wait::shown();
        let marked = match &told {
            // (Streamline was told of the frame by this number.)
            Some(told) => {
                reflex::present_start(told.number);
                told.number
            }
            None => reflex::present_begin(),
        };
        tickhold::presented(marked, number);
        let makes = told.as_ref().is_some_and(Turn::makes);
        let out = Out { loose: dlss && chain.streamline.is_some() && through::unsynced(), ..chain.out() };
        let counts = counts_refreshes(makes, chain.intel.is_some(), out.loose, reflex::vsync_hold());
        tickhold::synced_to(if counts { refresh::waited(chain.window) } else { None });
        let began = Instant::now();
        let paced = paces_itself(self.generated.on(), chain.intel.is_some(), makes, dlss, chain.streamline.is_some());
        let (done, mut more) = match &mut chain.intel {
            Some(intel) => intel.proxy.presenting(|| out.present(paced, false)),
            None => (out.present(paced, false), 0),
        };
        if let Some(lists) = deferred_end {
            lists.is_over(reads);
        }
        let took = began.elapsed().as_micros() as u64;
        tickhold::blocked(marked, took);
        reflex::present_end(marked, took);
        if let Some(through) = &mut chain.streamline {
            more = through.presented(told, done.is_ok());
        }
        done?;
        presented(more > 0);
        frames::given_with(more);
        super::rr::sync_glass_rays();
        self.shown += 1;
        Ok(true)
    }
}

/// Records one real present for startup trial rollback and periodically re-checks NVIDIA's FG multiplier override.
pub(super) fn presented(fg_ran: bool) {
    static LAST_EVAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let eval = super::dlss::evaluated();
    let upscaler_ran = LAST_EVAL.swap(eval, std::sync::atomic::Ordering::Relaxed) != eval;
    crate::settings::trial_tick_present(crate::settings::trials::Group::Upscaler, upscaler_ran);
    crate::settings::trial_tick_present(crate::settings::trials::Group::FrameGen, fg_ran);
    if let Some(card) = super::card::get() {
        super::driver_profile::maybe_recheck_driver_fg_multiplier(card.vendor, &card.device, fg_ran || generate::asked().0 > 0);
    }
}

/// Whether a present is left to whoever paces the generated pictures, without [`refresh::wait`] before it. While DLSS's are asked for through Streamline's
/// buffers that is also so of a frame shown alone: a wait on the screen's refreshes before such a present made runs of frames of 50 ms and more.
fn paces_itself(ours: bool, intels: bool, makes: bool, dlss: bool, streamlines: bool) -> bool {
    ours || intels || makes || dlss && streamlines
}

impl Drop for State {
    fn drop(&mut self) {
        // (Nothing goes while the card has it. Of a device that is gone nobody has anything.)
        let _ = self.settle();
    }
}

/// What a buffer of the window's is used for.
#[derive(Clone, Copy)]
enum Use {
    /// Of a texture of ours, between lists.
    Home,
    Shown,
    Target,
    CopiedFrom,
}

impl Use {
    fn api(self) -> (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS, D3D12_BARRIER_LAYOUT) {
        match self {
            Use::Home => (D3D12_BARRIER_SYNC_ALL, D3D12_BARRIER_ACCESS_COMMON, D3D12_BARRIER_LAYOUT_COMMON),
            Use::Shown => (D3D12_BARRIER_SYNC_NONE, D3D12_BARRIER_ACCESS_NO_ACCESS, D3D12_BARRIER_LAYOUT_PRESENT),
            Use::Target => (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET),
            Use::CopiedFrom => (D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_SOURCE, D3D12_BARRIER_LAYOUT_COPY_SOURCE),
        }
    }
}

/// # Safety
/// An open list; `buffer` lives until it has run.
unsafe fn barrier(list: &ID3D12GraphicsCommandList7, buffer: &ID3D12Resource, from: Use, to: Use) {
    let ((sync, access, layout), (next, wants, then)) = (from.api(), to.api());
    let one = [D3D12_TEXTURE_BARRIER {
        SyncBefore: sync,
        SyncAfter: next,
        AccessBefore: access,
        AccessAfter: wants,
        LayoutBefore: layout,
        LayoutAfter: then,
        // SAFETY: a borrowed pointer the barrier never releases.
        pResource: unsafe { std::mem::transmute_copy(buffer) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    }];
    let group = [D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_TEXTURE,
        NumBarriers: 1,
        Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: one.as_ptr() },
    }];
    // SAFETY: the caller's.
    unsafe { list.Barrier(&group) };
}

/// Records a copy of `buffer`, which is to be copied from, into memory of the processor's.
///
/// # Safety
/// As [`barrier`].
unsafe fn read_back(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList7,
    buffer: &ID3D12Resource,
) -> Result<(ID3D12Resource, D3D12_SUBRESOURCE_FOOTPRINT), String> {
    #[cfg(test)]
    if FAIL_NEXT_READBACK.replace(false) {
        return Err("injected picture readback failure".into());
    }
    let (mut at, mut bytes) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
    let mut to: Option<ID3D12Resource> = None;
    // SAFETY: questions about a live texture, a plain creation, and a copy of all of it into a buffer made for that.
    unsafe {
        device.GetCopyableFootprints(&buffer.GetDesc(), 0, 1, 0, Some(&mut at), None, None, Some(&mut bytes));
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
        device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut to)
            .map_err(err("memory for a picture of the window"))?;
        let to = to.as_ref().ok_or("no memory for a picture of the window")?;
        let place = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(r),
            Type: kind,
            Anonymous: what,
        };
        let from = place(buffer, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let into = place(to, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: at });
        list.CopyTextureRegion(&into, 0, 0, 0, &from, None);
    }
    Ok((to.ok_or("no memory for a picture of the window")?, at.Footprint))
}

/// What is in memory of the processor's that the card wrote.
fn mapped(from: &ID3D12Resource) -> Result<Vec<u8>, String> {
    let mut p = std::ptr::null_mut();
    // SAFETY: the card is through with it (the caller waited); read within its size.
    unsafe {
        from.Map(0, None, Some(&mut p)).map_err(err("a picture of the window"))?;
        let bytes = std::slice::from_raw_parts(p.cast::<u8>(), from.GetDesc().Width as usize).to_vec();
        from.Unmap(0, None);
        Ok(bytes)
    }
}

// ---------------------------------------------------------------------------
// The panels
// ---------------------------------------------------------------------------

type Uploaded = Result<Vec<Sheet>, String>;
type Growth = Sender<(Vec<Arc<Pane>>, Sender<Uploaded>)>;

#[derive(Default)]
struct Sheets {
    all: Vec<Sheet>,
    /// Pixel storage beyond the shared page depends on what was painted. Only the
    /// allocator thread enters the driver for growth, and only on a cache miss.
    growth: Option<Growth>,
}

impl Sheets {
    fn start(&mut self, device: &ID3D12Device) -> Result<(), String> {
        if self.growth.is_none() {
            let (request, jobs) = mpsc::channel::<(Vec<Arc<Pane>>, Sender<Uploaded>)>();
            let device = device.clone();
            std::thread::Builder::new().name("pc-panel-uploads".into()).spawn(move || {
                for (panes, send) in jobs {
                    let made = panes.iter().map(|pane| Sheet::new(&device, pane)).collect();
                    // A resize or chain retirement can cancel a pending publication.
                    let _ = send.send(made);
                }
            }).map_err(|e| format!("the panel upload thread: {e}"))?;
            self.growth = Some(request);
        }
        Ok(())
    }

    fn request(growth: &Growth, panes: Vec<Arc<Pane>>) -> Result<Receiver<Uploaded>, String> {
        let (send, ready) = mpsc::channel();
        growth.send((panes, send)).map_err(|_| "the panel upload thread stopped")?;
        Ok(ready)
    }

    /// Ordinary and generated lists need their sheet immediately. Streamline has
    /// already published all of its sheets before recording starts.
    fn grow(&self, device: &ID3D12Device, pane: &Arc<Pane>) -> Result<Sheet, String> {
        let Some(growth) = &self.growth else { return Sheet::new(device, pane) };
        let ready = Self::request(growth, vec![pane.clone()])?;
        ready.recv().map_err(|_| "the panel upload thread stopped")??.pop().ok_or_else(|| "no panel upload".into())
    }

    /// A real submission owns every sheet reserved for it, until its signal.
    fn sent(&mut self, n: u64) {
        for sheet in &mut self.all {
            if sheet.until == u64::MAX {
                sheet.until = n;
            }
            sheet.previous_until = None;
        }
    }

    /// Restore the last reader only when the recording did not go to the card. On other errors an uncertain reader stays reserved.
    fn recover(&mut self, abandoned: bool) {
        for sheet in &mut self.all {
            if let Some(previous) = sheet.previous_until.take().filter(|_| abandoned) {
                sheet.until = previous;
            }
        }
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.all.len()
    }
}

/// Memory of the processor's that the card reads a panel from.
struct Sheet {
    buffer: ID3D12Resource,
    offset: usize,
    /// Where it lies for the processor, and how many texels fit.
    at: *mut u32,
    texels: usize,
    has: Option<Arc<Pane>>,
    /// The present that read it last ([`Air`]); [`u64::MAX`]: the one that is made now.
    until: u64,
    /// Its reader before the current recording reserved it (which may still be in flight).
    previous_until: Option<u64>,
}

// SAFETY: `at` is the buffer's own memory, which anybody may write who has the sheet.
unsafe impl Send for Sheet {}

impl Sheet {
    fn holds(&self, pane: &Arc<Pane>) -> bool {
        self.has.as_ref().is_some_and(|p| Arc::ptr_eq(p, pane))
    }

    fn write(&mut self, pane: &Arc<Pane>) -> Result<(), String> {
        if pane.texels.len() > self.texels {
            return Err("the panel does not fit its sheet".into());
        }
        // SAFETY: the sheet is new or its fence has passed, and the texels fit.
        unsafe { std::ptr::copy_nonoverlapping(pane.texels.as_ptr(), self.at, pane.texels.len()) };
        self.has = Some(pane.clone());
        Ok(())
    }

    /// Where the card finds `pane`; the card is through with every present up to `done`. A sheet has a panel for as long as that is shown; then
    /// another gets it.
    fn of(sheets: &mut Sheets, device: &ID3D12Device, pane: &Arc<Pane>, done: u64) -> Result<u64, String> {
        // (The card reads as many as the size says, whether they are there or not.)
        if pane.texels.len() != pane.size.iter().map(|&n| n as usize).product::<usize>() {
            return Err(format!("{} texels for {:?}", pane.texels.len(), pane.size));
        }
        let sheet = if let Some(s) = sheets.all.iter_mut().find(|s| s.holds(pane)) {
            s
        } else if let Some(s) = sheets.all.iter_mut().find(|s| s.until <= done && s.texels >= pane.texels.len()) {
            s.write(pane)?;
            s
        } else {
            let sheet = sheets.grow(device, pane)?;
            // The shared page stays with the pass even when a larger panel comes along.
            sheets.all.retain(|s| s.offset != 0 || s.until > done);
            sheets.all.push(sheet);
            sheets.all.last_mut().ok_or("no sheet")?
        };
        sheet.previous_until.get_or_insert(sheet.until);
        sheet.until = u64::MAX;
        // SAFETY: a plain question.
        Ok(unsafe { sheet.buffer.GetGPUVirtualAddress() } + sheet.offset as u64)
    }

    fn new(device: &ID3D12Device, pane: &Arc<Pane>) -> Result<Sheet, String> {
        let texels = pane.texels.len();
        let (buffer, at) = Self::upload(device, 4 * texels.max(1) as u64)?;
        let mut sheet = Sheet { buffer, offset: 0, at, texels, has: None, until: 0, previous_until: None };
        sheet.write(pane)?;
        Ok(sheet)
    }

    fn upload(device: &ID3D12Device, bytes: u64) -> Result<(ID3D12Resource, *mut u32), String> {
        #[cfg(test)]
        {
            if FAIL_NEXT_UPLOAD.replace(false) {
                return Err("injected panel upload failure".into());
            }
            let (psos, uploads) = PRESENT_CREATIONS.get();
            PRESENT_CREATIONS.set((psos, uploads + 1));
        }
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
        let (mut buffer, mut at): (Option<ID3D12Resource>, _) = (None, std::ptr::null_mut());
        // SAFETY: a plain creation; it stays mapped as long as it lives.
        unsafe {
            device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_GENERIC_READ, None, &mut buffer)
                .map_err(err("memory for a panel"))?;
            let buffer = buffer.ok_or("no memory for a panel")?;
            buffer.Map(0, Some(&D3D12_RANGE::default()), Some(&mut at)).map_err(err("memory for a panel"))?;
            Ok((buffer, at.cast()))
        }
    }
}

// ---------------------------------------------------------------------------
// The lists
// ---------------------------------------------------------------------------

/// Who has a queue.
#[derive(Clone, Copy, PartialEq, Debug)]
enum By {
    Engine,
    /// The window, if it has one of its own.
    Window,
    /// What is computed while the engine's draws the next frame.
    Beside,
    /// The end of a frame, where that is not the window's.
    End,
}

/// One list, and what it needs until it has run.
struct Flight {
    list: ID3D12GraphicsCommandList7,
    allocator: ID3D12CommandAllocator,
    /// The signal behind it, and in whose queue it was.
    until: u64,
    by: By,
    pictures: Vec<Arc<Tex>>,
    keeps: Vec<Box<dyn std::any::Any + Send>>,
    holds: Holds,
}

/// What nearly every frame keeps has a place here, and needs no box of its own among [`Flight::keeps`].
#[derive(Default)]
struct Holds {
    /// What neural rendering made of the picture.
    worked: Option<ID3D12Resource>,
    /// What the window shows, without what lies over the picture.
    bare: Option<ID3D12Resource>,
    /// The picture that Frame Warp turned.
    own: Option<ID3D12Resource>,
    copies: Option<Arc<generate::Copies>>,
}

impl Holds {
    fn inputs(&mut self, keeps: &mut warp::Keeps, copies: &Arc<generate::Copies>, own: Option<&ID3D12Resource>) {
        hold(&mut self.copies, keeps, copies.clone());
        if let Some(own) = own {
            hold(&mut self.own, keeps, own.clone());
        }
    }
}

/// `what` stays until the list has run. (Whatever has the place already does so as well.)
fn hold<T: Send + 'static>(place: &mut Option<T>, keeps: &mut warp::Keeps, what: T) {
    if place.is_none() && screen_opt2() { *place = Some(what) } else { keeps.push(Box::new(what)) }
}

impl Flight {
    fn clear_holds(&mut self) {
        self.pictures.clear();
        self.keeps.clear();
        self.holds = Holds::default();
    }

    fn retire_completed(&mut self, done: &[u64; 4]) {
        let completed = done[self.by as usize];
        // Never count device removal or an unsubmitted list as completion.
        if self.until != 0 && completed != u64::MAX && self.until <= completed {
            self.clear_holds();
        }
    }

    fn new(device: &ID3D12Device, kind: D3D12_COMMAND_LIST_TYPE) -> Result<Flight, String> {
        // SAFETY: plain creations. (A new list is open; it is closed so that both kinds begin alike.)
        let (allocator, list) = unsafe {
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(kind).map_err(err("memory for the present's list"))?;
            let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, kind, &allocator, None).map_err(err("the present's list"))?;
            list.Close().map_err(err("the present's list"))?;
            (allocator, list.cast::<ID3D12GraphicsCommandList7>().map_err(err("a list that knows barriers"))?)
        };
        Ok(Flight { allocator, list, until: 0, by: By::Engine, pictures: Vec::new(), keeps: Vec::new(), holds: Holds::default() })
    }
}

/// The present's lists.
struct Air {
    /// Of each queue ([`By`]). The numbers rise over all of them.
    fences: [ID3D12Fence; 4],
    n: u64,
    /// The last number each was given.
    last: [u64; 4],
    all: Vec<Flight>,
    /// Those that only compute.
    beside: Vec<Flight>,
    /// The recording that has not been submitted: its slot and whether it only computes.
    recording: Option<(usize, bool)>,
}

impl Air {
    fn new(device: &ID3D12Device) -> Result<Air, String> {
        // SAFETY: a plain creation.
        let fence = || unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.map_err(err("a fence for the present"));
        Ok(Air { fences: [fence()?, fence()?, fence()?, fence()?], n: 0, last: [0; 4], all: Vec::new(), beside: Vec::new(), recording: None })
    }

    /// The last number one of the queues has come to.
    fn done(&self, by: By) -> u64 {
        // SAFETY: a plain query.
        unsafe { self.fences[by as usize].GetCompletedValue() }
    }

    /// `next`, another queue, goes on when the engine's is through with all it was given so far.
    fn after_engine(&mut self, engine: &ID3D12CommandQueue, next: &ID3D12CommandQueue) -> Result<(), String> {
        self.signal(engine, By::Engine)?;
        self.after(next, By::Engine)
    }

    /// `next` goes on when the queue of `by` is through with our last list there. (Not with the present behind it: that may wait for the screen.)
    fn after(&self, next: &ID3D12CommandQueue, by: By) -> Result<(), String> {
        self.behind(next, by, self.last[by as usize])
    }

    /// `next` goes on when the queue of `by` has come to `n`.
    fn behind(&self, next: &ID3D12CommandQueue, by: By, n: u64) -> Result<(), String> {
        if n == 0 {
            return Ok(());
        }
        // SAFETY: a fence of ours.
        unsafe { next.Wait(&self.fences[by as usize], n) }.map_err(err("one queue behind the other"))
    }

    fn signal(&mut self, queue: &ID3D12CommandQueue, by: By) -> Result<u64, String> {
        self.n += 1;
        self.last[by as usize] = self.n;
        // SAFETY: a fence of ours.
        unsafe { queue.Signal(&self.fences[by as usize], self.n) }.map_err(err("a present"))?;
        Ok(self.n)
    }

    /// Until the card has come to `n`.
    fn wait(&self, n: u64, by: By) -> Result<(), String> {
        let fence = &self.fences[by as usize];
        // SAFETY: a fence of ours. (Without an event the call itself waits.)
        unsafe {
            if fence.GetCompletedValue() < n {
                fence.SetEventOnCompletion(n, Default::default()).map_err(err("a present"))?;
            }
        }
        Ok(())
    }

    /// Until the card is through with all, the last present as well: it comes after its list, and has the window's buffer until it is done.
    /// `queues`: as [`By`] has them.
    fn settle(&mut self, queues: [Option<&ID3D12CommandQueue>; 4]) -> Result<(), String> {
        for (queue, by) in queues.into_iter().zip([By::Engine, By::Window, By::Beside, By::End]) {
            if let Some(queue) = queue {
                let n = self.signal(queue, by)?;
                self.wait(n, by)?;
            }
        }
        Ok(())
    }

    /// A recording abandoned before ExecuteCommandLists never used its allocator on the card. Replace both objects in the same slot:
    /// a partial list may not close successfully, and a list whose Close failed cannot be reset. Keep its prior, completed signal.
    fn discard_recording(&mut self, device: &ID3D12Device) -> Result<bool, String> {
        let Some((i, beside)) = self.recording else { return Ok(false) };
        let (all, kind) = if beside { (&mut self.beside, D3D12_COMMAND_LIST_TYPE_COMPUTE) } else { (&mut self.all, D3D12_COMMAND_LIST_TYPE_DIRECT) };
        let f = &mut all[i];
        let mut replacement = Flight::new(device, kind)?;
        (replacement.until, replacement.by) = (f.until, f.by);
        let Flight { list, allocator, pictures, keeps, holds, .. } = std::mem::replace(f, replacement);
        drop(list);
        drop(allocator);
        drop((pictures, keeps, holds));
        super::work::window_discarded(Self::clock(i, beside));
        self.recording = None;
        Ok(true)
    }

    /// An open list: its place.
    fn open(&mut self, device: &ID3D12Device) -> Result<usize, String> {
        self.opened(device, false)
    }

    /// The same with one that only computes, if `beside`: its place among those.
    fn opened(&mut self, device: &ID3D12Device, beside: bool) -> Result<usize, String> {
        self.discard_recording(device)?;
        let done = [By::Engine, By::Window, By::Beside, By::End].map(|by| self.done(by));
        if !beside && super::dlss_inputs::vram_trim() {
            // A paused NR session stops submitting compute work. Waiting for
            // allocator reuse would pin its model until there is room to resume.
            for flight in &mut self.beside {
                flight.retire_completed(&done);
            }
            // Drop old pictures promptly under pressure, using the fence
            // snapshot already needed to open the next list.
            if super::card::short() {
                for flight in &mut self.all {
                    flight.retire_completed(&done);
                }
            }
        }
        let (all, kind) = if beside { (&mut self.beside, D3D12_COMMAND_LIST_TYPE_COMPUTE) } else { (&mut self.all, D3D12_COMMAND_LIST_TYPE_DIRECT) };
        let oldest = (0..all.len()).min_by_key(|&i| all[i].until);
        let i = match oldest {
            Some(i) if all[i].until <= done[all[i].by as usize] || all.len() >= IN_THE_AIR => i,
            _ => {
                all.push(Flight::new(device, kind)?);
                all.len() - 1
            }
        };
        let (until, by) = (all[i].until, all[i].by);
        self.wait(until, by)?;
        let f = if beside { &mut self.beside[i] } else { &mut self.all[i] };
        f.clear_holds();
        // SAFETY: the card is through with both.
        unsafe {
            f.allocator.Reset().map_err(err("the present's list again"))?;
            f.list.Reset(&f.allocator, None).map_err(err("the present's list again"))?;
        }
        self.recording = Some((i, beside));
        super::work::window_begins(&f.list, Self::clock(i, beside), beside);
        Ok(i)
    }

    /// The number of a list for [`super::work`].
    fn clock(i: usize, beside: bool) -> usize {
        2 * i + usize::from(beside)
    }

    /// The list at `i` goes to the card, in the queue of `by` (one that only computes, if that is [`By::Beside`]).
    fn fly(&mut self, i: usize, queue: &ID3D12CommandQueue, by: By) -> Result<(), String> {
        let beside = by == By::Beside;
        if self.recording != Some((i, beside)) {
            return Err("the present's list is not recording".into());
        }
        let f = if beside { &mut self.beside[i] } else { &mut self.all[i] };
        let list: ID3D12CommandList = f.list.cast().map_err(err("the present's list"))?;
        super::work::window_ends(&f.list, Self::clock(i, beside));
        #[cfg(test)]
        if FAIL_NEXT_PRESENT_CLOSE.replace(false) {
            return Err("injected present close failure".into());
        }
        // SAFETY: a list of ours, closed here; what it uses is kept with it.
        unsafe { f.list.Close().map_err(err("the present's list closes"))? };
        // After this boundary the recording must never be discarded, even if the subsequent signal fails.
        self.recording = None;
        (f.until, f.by) = (self.n + 1, by);
        // SAFETY: the list is closed and its resources are kept until its signal.
        unsafe { queue.ExecuteCommandLists(&[Some(list)]) };
        self.signal(queue, by).map(drop)
    }
}

// ---------------------------------------------------------------------------
// The window's buffers
// ---------------------------------------------------------------------------

struct Chain {
    /// The buffers, and their views. (They go before what made them does.)
    targets: Vec<(ID3D12Resource, D3D12_CPU_DESCRIPTOR_HANDLE)>,
    views: ID3D12DescriptorHeap,
    /// The buffers are those of NVIDIA's Streamline.
    streamline: Option<Through>,
    /// Keeps the desktop visual attached while another program holds the old HWND swap chain.
    composition: Option<over::Over>,
    swap: IDXGISwapChain3,
    /// How many buffers there are.
    count: u32,
    window: usize,
    size: [u32; 2],
    format: DXGI_FORMAT,
    /// A present need not wait for the screen's refresh (one of variable refresh follows it).
    tears: bool,
    /// It shows HDR10.
    bright: bool,
    /// The buffers are those of Intel's frame generation. (The last to go: whoever has a buffer has to be done with it before.)
    intel: Option<Intel>,
}

struct Intel {
    proxy: xefg::Proxy,
    /// What the window shows, without the interface.
    bare: (ID3D12Resource, D3D12_CPU_DESCRIPTOR_HANDLE),
}

impl Chain {
    /// Darner 4c86811 (GPL-3.0-or-later). After all queues settle, give overlays a resize
    /// notification so they can release their buffer references before the next chain is made.
    fn retire(mut self) {
        self.targets.clear();
        if let Some(through) = self.streamline.take() {
            // Drop disables and frees DLSS-G while the proxy is still alive. A
            // dummy resize here would ask the proxy to allocate another set.
            drop(through);
            return;
        }
        if self.composition.is_none() {
            // SAFETY: the present turn is locked and no list of ours still uses a back buffer.
            if let Err(e) = unsafe { self.swap.ResizeBuffers(self.count, 8, 8, self.format, flags(self.tears)) } {
                tracing::warn!("PC renderer: could not shrink the retiring swap chain: {e}");
            }
        }
    }

    fn new(device: &ID3D12Device, queue: &ID3D12CommandQueue, window: usize, size: [u32; 2], format: DXGI_FORMAT, hands: Hands, dlss: bool) -> Result<Chain, String> {
        let hwnd = HWND(window as *mut _);
        let count = if hands == Hands::Streamlines { proxied_buffers(dlss) } else { buffers() };
        // SAFETY: plain creations for a window of this process.
        let mut chain = unsafe {
            let factory: IDXGIFactory5 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).map_err(err("a window's buffers"))?;
            let mut can = BOOL(0);
            let asked = factory.CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING, (&raw mut can).cast(), size_of::<BOOL>() as u32);
            let mut tears = asked.is_ok() && can.as_bool() && !on("LARP_NO_TEARING");
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size[0],
                Height: size[1],
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: count,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                Flags: flags(tears).0 as u32,
                ..Default::default()
            };
            // (The buffers are named last, to go first if this comes to nothing.)
            let mut composition = None;
            let (proxy, swap) = if let Hands::Intels(many) = hands {
                let (swap, proxy) = xefg::Proxy::new(device, queue, hwnd, &desc, &factory, many)?;
                (Some(proxy), swap)
            } else {
                // (What the display can do was asked of Windows' own; Streamline's makes the buffers, with that one behind it.)
                let its = if hands == Hands::Streamlines { Some(streamline::upgrade_factory(&factory).ok_or("Streamline takes no window")?) } else { None };
                let maker: &IDXGIFactory2 = its.as_ref().unwrap_or(&factory);
                let swap = match maker.CreateSwapChainForHwnd(queue, hwnd, &desc, None, None) {
                    Ok(swap) => swap,
                    // The generator paths fall back through Hands::Windows first. Composition
                    // has no tearing flag and bypasses only the unavailable HWND attachment.
                    Err(why) if hands == Hands::Windows => {
                        tears = false;
                        let desc = DXGI_SWAP_CHAIN_DESC1 { Flags: flags(false).0 as u32, ..desc };
                        let swap = factory.CreateSwapChainForComposition(queue, &desc, None)
                            .map_err(|e| format!("window buffers failed ({why}), composition buffers failed ({e})"))?;
                        composition = Some(over::Over::new(window, &swap)
                            .map_err(|e| format!("window buffers failed ({why}), DirectComposition failed ({e})"))?);
                        tracing::warn!("PC renderer: HWND swap chain unavailable ({why}), presenting through DirectComposition");
                        swap
                    }
                    Err(e) => return Err(err("a window's buffers")(e)),
                };
                (None, swap.cast::<IDXGISwapChain3>().map_err(err("a window's buffers"))?)
            };
            // (Alt+Enter is the window's own affair: what DXGI makes of it shows nothing of a chain like this.)
            if let Err(e) = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER) {
                tracing::warn!("PC renderer: DXGI still handles Alt+Enter: {e}");
            }
            let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV, NumDescriptors: count + 2, ..Default::default() };
            let views: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc).map_err(err("views of a window's buffers"))?;
            // (Behind the window buffers are the HUD-less image and the UI coverage mask.)
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
            let view = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: views.GetCPUDescriptorHandleForHeapStart().ptr + step * count as usize };
            let intel = match proxy {
                None => None,
                Some(proxy) => {
                    let texture = generate::texture(device, &generate::plain(size, format, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET))?;
                    device.CreateRenderTargetView(&texture, None, view);
                    Some(Intel { proxy, bare: (texture, view) })
                }
            };
            let streamline = (hands == Hands::Streamlines).then(|| Through::new(view, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: view.ptr + step }));
            Chain { targets: Vec::new(), views, streamline, composition, swap, count, window, size, format, tears, bright: false, intel }
        };
        chain.take(device)?;
        tracing::info!(
            "PC renderer: the window shows {}x{} of format {}{}{}",
            size[0],
            size[1],
            format.0,
            if chain.streamline.is_some() { format!(", through Streamline, in {count} buffers") } else { String::new() },
            if chain.out().past_refresh() && refresh::interval() == 0 { ", not held by the screen's refresh" } else { "" }
        );
        Ok(chain)
    }

    /// The buffers as they are now.
    fn take(&mut self, device: &ID3D12Device) -> Result<(), String> {
        // SAFETY: views of live buffers in a heap that has room for them.
        unsafe {
            let first = self.views.GetCPUDescriptorHandleForHeapStart().ptr;
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV) as usize;
            for i in 0..self.count {
                let buffer: ID3D12Resource = self.swap.GetBuffer(i).map_err(err("a window's buffer"))?;
                let view = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first + step * i as usize };
                let desc = D3D12_RENDER_TARGET_VIEW_DESC { Format: self.format, ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D, ..Default::default() };
                device.CreateRenderTargetView(&buffer, Some(&desc), view);
                self.targets.push((buffer, view));
            }
        }
        self.bright = hdr::dress(&self.swap, self.format);
        Ok(())
    }

    /// Whether DLSS's pictures are asked for and Streamline has more buffers than it is to have for them: then the window gets new ones. (Resizing says it
    /// went well with another number, but Streamline keeps the one it began with. Fewer stay when nobody asks any more: that is no reason for new ones.)
    fn too_many(&self, dlss: bool) -> bool {
        dlss && self.streamline.is_some() && self.count > proxied_buffers(true)
    }

    /// The engine's picture has another size or format. (The card is through with every present.)
    fn change(&mut self, device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT, pass: &mut Pass, sheets: &mut Sheets) -> Result<(), String> {
        self.targets.clear();
        if let Some(through) = &mut self.streamline {
            through.changes();
        }
        // Generation is off and all lists using the old format have finished.
        if let Err(why) = pass.prewarm(device, format, sheets) {
            tracing::warn!(why, "PC renderer: overlay prewarm failed; falling back to lazy init");
        }
        // SAFETY: nobody has a buffer any more.
        unsafe { self.swap.ResizeBuffers(self.count, size[0], size[1], format, flags(self.tears)) }.map_err(err("a window's buffers in another size"))?;
        (self.size, self.format) = (size, format);
        self.take(device)?;
        tracing::info!("PC renderer: the window shows {}x{} of format {} now", size[0], size[1], format.0);
        Ok(())
    }

    /// As [`Laid::white`], as the player has it now.
    fn white(&self) -> f32 {
        if self.bright { hdr::white() } else { 0.0 }
    }

    /// What a present needs of all this. (Intel's library shows its own pictures the way it is asked for ours: past the refresh each would be torn, so
    /// they wait for it, the newest first, as in Tequila; `LARP_XESS_ALLOW_TEARING=1`: they do not.)
    fn out(&self) -> Out {
        static INTELS: OnceLock<bool> = OnceLock::new();
        let tears = self.tears && (self.intel.is_none() || *INTELS.get_or_init(|| on("LARP_XESS_ALLOW_TEARING")));
        Out { swap: self.swap.clone(), window: self.window, size: self.size, tears, loose: false }
    }
}

/// The window's buffers as far as a present needs them. (To go before the window's turn does: nobody can make others while this has them.)
struct Out {
    swap: IDXGISwapChain3,
    window: usize,
    size: [u32; 2],
    tears: bool,
    /// It waits for no refresh although V-Sync is asked for, and tears no picture ([`through::unsynced`]).
    loose: bool,
}

impl Out {
    /// Whether a present goes past the screen's refresh. Pictures larger than the screen the window is on now are left to the desktop, which makes them
    /// smaller.
    fn past_refresh(&self) -> bool {
        self.tears && !window::larger_than_screen(self.size)
    }

    /// Generated frames have their own pacing, but still honour explicit VSync.
    fn present(&self, paced: bool, generated: bool) -> Result<(), String> {
        hdr::refresh_metadata(&self.swap);
        let even = if paced {
            refresh::clear_holds();
            false
        } else {
            refresh::wait(&self.swap, frames::drawn())
        };
        let interval = if self.loose { 0 } else { refresh::interval() };
        let how = present_flags(interval, !even && !self.loose && self.past_refresh());
        // (With V-Sync a frame of a lower limit stays for a whole number of refreshes.)
        let alone = interval != 0 && !paced && !even && super::generate::wanted().unwrap_or(0) == 0 && !warp::wanted();
        let held = vblanks::held(self.window, alone);
        super::antilag::present(generated);
        // SAFETY: the window's own buffers, which nothing draws into now but what was sent.
        unsafe { self.swap.Present(interval * held, how) }.ok().map_err(err("a present"))?;
        vblanks::drain_window(&self.swap, held);
        Ok(())
    }
}

/// Whether the tick hold is to compare the pictures with the screen's refreshes ([`tickhold::roomy_for`]). Where DLSS makes some of them (`makes`), or
/// its presents wait for no refresh although V-Sync is asked for (`loose`), only with `hold` ([`reflex::vsync_hold`]). Intel's has a latency library of its own.
const fn counts_refreshes(makes: bool, intel: bool, loose: bool, hold: bool) -> bool {
    !intel && (hold || !makes && !loose)
}

fn present_flags(interval: u32, tears: bool) -> DXGI_PRESENT {
    if interval == 0 && tears { DXGI_PRESENT_ALLOW_TEARING } else { DXGI_PRESENT(0) }
}

pub(super) fn on(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true"))
}

fn flags(tears: bool) -> DXGI_SWAP_CHAIN_FLAG {
    if tears { DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING } else { DXGI_SWAP_CHAIN_FLAG(0) }
}

// ---------------------------------------------------------------------------
// The draw
// ---------------------------------------------------------------------------

/// A picture of the engine's.
#[derive(Clone, Copy)]
struct Part<'a> {
    texture: &'a ID3D12Resource,
    format: DXGI_FORMAT,
    /// It is made for a screen in HDR.
    bright: bool,
}

/// What the window is to show.
struct Laid<'a> {
    under: Part<'a>,
    over: Option<Part<'a>>,
    /// On a screen in HDR: how bright white is that nobody made for it (nits). 0: the screen is none.
    white: f32,
    /// On a screen in HDR: the interface is laid over the picture as light, its white so bright ([`hdr::laid_as_light`]).
    shines: Option<f32>,
}

// Nerr / beef-71 244bfca and 835b4ea (GPL-3.0-or-later). One upload page holds a strip of
// aligned slots per flight. Append pages instead of replacing storage referenced by a live list.
const CBV_STRIDE: usize = D3D12_CONSTANT_BUFFER_DATA_PLACEMENT_ALIGNMENT as usize;
const PANEL_PAGE: usize = 64 << 10;
const PANES: usize = PANEL_PAGE / (IN_THE_AIR * CBV_STRIDE);
// Eight constants per flight in the first 16 KiB. The rest is a mapped pixel sheet.
// Additional panels use the same shader with inline constants, without a draw limit.
const SHARED_PANES: usize = 8;
const SHEET_OFFSET: usize = SHARED_PANES * IN_THE_AIR * CBV_STRIDE;

#[derive(Default)]
struct PanelSlots {
    pages: Vec<(ID3D12Resource, usize)>,
    shared: bool,
    flight: usize,
    next: usize,
}

impl PanelSlots {
    fn prewarm(&mut self, device: &ID3D12Device, sheets: &mut Sheets) -> Result<(), String> {
        if self.shared {
            // All queues settled. Release large menu sheets and their old queue's fence values.
            sheets.all.retain(|s| s.offset != 0);
            for sheet in &mut sheets.all {
                sheet.has = None;
                sheet.until = 0;
                sheet.previous_until = None;
            }
        } else {
            let (buffer, cpu) = Sheet::upload(device, PANEL_PAGE as u64)?;
            sheets.start(device)?;
            // A previous failure may have left lazy pages. The shared page must be page zero.
            self.pages.clear();
            sheets.all.clear();
            // SAFETY: the first SHEET_OFFSET bytes belong to the disjoint CBV slots below.
            let at = unsafe { cpu.byte_add(SHEET_OFFSET) };
            sheets.all.push(Sheet {
                buffer: buffer.clone(), offset: SHEET_OFFSET, at, texels: (PANEL_PAGE - SHEET_OFFSET) / 4, has: None, until: 0, previous_until: None,
            });
            self.pages.push((buffer, cpu as usize));
            self.shared = true;
        }
        Ok(())
    }

    fn slot(&self) -> (usize, usize) {
        if self.shared {
            return (0, (self.flight * SHARED_PANES + self.next) * CBV_STRIDE);
        }
        (self.next / PANES, (self.flight * PANES + self.next % PANES) * CBV_STRIDE)
    }

    fn put(&mut self, device: &ID3D12Device, constants: &[u32; 8]) -> Result<u64, String> {
        if self.flight >= IN_THE_AIR || self.shared && self.next >= SHARED_PANES {
            return Err("no panel constant slot".into());
        }
        let (page, offset) = self.slot();
        if page == self.pages.len() {
            let (buffer, cpu) = Sheet::upload(device, PANEL_PAGE as u64)?;
            self.pages.push((buffer, cpu as usize));
        }
        let (buffer, cpu) = self.pages.get(page).ok_or("no panel constant page")?;
        self.next += 1; // Advance only after successful allocation.
        // SAFETY: Air::open waited for this list. Each panel has a unique slot until the next reuse.
        unsafe {
            std::ptr::copy_nonoverlapping(constants.as_ptr(), (cpu + offset) as *mut u32, constants.len());
            Ok(buffer.GetGPUVirtualAddress() + offset as u64)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Draw {
    Picture,
    Coverage,
    Panel,
    InlinePanel,
}

struct Pass {
    signature: ID3D12RootSignature,
    pane_signature: Option<ID3D12RootSignature>,
    slots: PanelSlots,
    /// Independent pairs per flight for the back buffer, HUD-less image, and R8 UI coverage.
    views: ID3D12DescriptorHeap,
    /// Keep both panel pipelines alive if we fall back after recording any CBV draws.
    made: Vec<((DXGI_FORMAT, Draw), ID3D12PipelineState)>,
    /// What the player wants of the picture.
    wanted: fn() -> Wanted,
    /// A single snapshot for both RenoDX activation and the independently calibrated game interface.
    renodx_ui: fn() -> Option<f32>,
    #[cfg(test)]
    test_lut_graded: bool,
}

impl Pass {
    /// Called only at chain creation or after all queues have settled for a resize.
    /// The HUD-less draw uses the window's RTV format too. Keep only this format's
    /// pipelines; the upload page and root signatures belong to the device.
    fn prewarm(&mut self, device: &ID3D12Device, format: DXGI_FORMAT, sheets: &mut Sheets) -> Result<(), String> {
        static ON: OnceLock<bool> = OnceLock::new();
        if !*ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_PANEL_PREWARM")) {
            return Ok(());
        }
        // Keep every successful step. Missing pipelines and storage are retried by the draw that needs them.
        let mut failed = Vec::new();
        let mut report = |step: &'static str, why: String| {
            tracing::warn!(step, why, format = format.0, "PC renderer: overlay prewarm step failed");
            failed.push(step);
        };
        for (draw, step) in [(Draw::Picture, "picture"), (Draw::InlinePanel, "inline panel"), (Draw::Panel, "CBV panel")] {
            if draw == Draw::Panel && self.pane_signature.is_none() {
                continue;
            }
            if let Err(why) = self.pipeline(device, format, draw) {
                report(step, why);
            }
        }
        if let Err(why) = self.slots.prewarm(device, sheets) {
            report("panel slots", why);
        }
        self.made.retain(|((of, _), _)| *of == format);
        if failed.is_empty() { Ok(()) } else { Err(failed.join(", ")) }
    }

    fn panel_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature, String> {
        // screen.hlsl: cbuffer P at b0 and ByteAddressBuffer sheet at t0.
        let parameters = [D3D12_ROOT_PARAMETER_TYPE_CBV, D3D12_ROOT_PARAMETER_TYPE_SRV].map(|kind| D3D12_ROOT_PARAMETER1 {
            ParameterType: kind,
            Anonymous: D3D12_ROOT_PARAMETER1_0 { Descriptor: D3D12_ROOT_DESCRIPTOR1::default() },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
        });
        let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
            Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
            Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
                Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                    NumParameters: parameters.len() as u32,
                    pParameters: parameters.as_ptr(),
                    ..Default::default()
                },
            },
        };
        // SAFETY: descriptions and serialized bytes live through their calls.
        unsafe {
            let mut blob = None;
            D3D12SerializeVersionedRootSignature(&desc, &mut blob, None).map_err(err("the panel's root signature"))?;
            let blob = blob.ok_or("no root signature for a panel")?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            device.CreateRootSignature(0, bytes).map_err(err("the panel's root signature"))
        }
    }

    fn new(device: &ID3D12Device) -> Result<Pass, String> {
        let parameters = [
            D3D12_ROOT_PARAMETER1 {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER1_0 { Constants: D3D12_ROOT_CONSTANTS { Num32BitValues: TEXEL_WORDS as u32, ..Default::default() } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            // A panel's texels.
            D3D12_ROOT_PARAMETER1 {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
                Anonymous: D3D12_ROOT_PARAMETER1_0 { Descriptor: D3D12_ROOT_DESCRIPTOR1::default() },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            },
        ];
        let stretch = [D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            MaxLOD: D3D12_FLOAT32_MAX,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
            ..Default::default()
        }];
        let desc = D3D12_VERSIONED_ROOT_SIGNATURE_DESC {
            Version: D3D_ROOT_SIGNATURE_VERSION_1_1,
            Anonymous: D3D12_VERSIONED_ROOT_SIGNATURE_DESC_0 {
                Desc_1_1: D3D12_ROOT_SIGNATURE_DESC1 {
                    NumParameters: parameters.len() as u32,
                    pParameters: parameters.as_ptr(),
                    NumStaticSamplers: 1,
                    pStaticSamplers: stretch.as_ptr(),
                    Flags: D3D12_ROOT_SIGNATURE_FLAG_CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED,
                },
            },
        };
        // SAFETY: descriptions that live for the calls.
        unsafe {
            let mut blob = None;
            D3D12SerializeVersionedRootSignature(&desc, &mut blob, None).map_err(err("the present's root signature"))?;
            let blob = blob.ok_or("no root signature for the present")?;
            let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
            let heap = D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 6 * IN_THE_AIR as u32,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                ..Default::default()
            };
            let pane_signature = if super::dlss_inputs::says("LARP_PC_PANEL_CBV") {
                Self::panel_signature(device).inspect_err(|why| tracing::warn!("PC renderer: using inline panel constants: {why}")).ok()
            } else {
                None
            };
            Ok(Pass {
                pane_signature,
                slots: PanelSlots::default(),
                signature: device.CreateRootSignature(0, bytes).map_err(err("the present's root signature"))?,
                views: device.CreateDescriptorHeap(&heap).map_err(err("views for the present"))?,
                made: Vec::new(),
                wanted: Wanted::now,
                renodx_ui: hdr::renodx_ui,
                #[cfg(test)]
                test_lut_graded: false,
            })
        }
    }

    fn pipeline(&mut self, device: &ID3D12Device, format: DXGI_FORMAT, draw: Draw) -> Result<ID3D12PipelineState, String> {
        if let Some((_, p)) = self.made.iter().find(|(of, _)| *of == (format, draw)) {
            return Ok(p.clone());
        }
        #[cfg(test)]
        if FAIL_NEXT_PIPELINE.get() == Some(draw) {
            FAIL_NEXT_PIPELINE.set(None);
            return Err("injected pipeline failure".into());
        }
        let code = |c: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: c.as_ptr().cast(), BytecodeLength: c.len() };
        let pane = matches!(draw, Draw::Panel | Draw::InlinePanel);
        let pixel: &[u8] = match draw {
            Draw::Coverage => include_bytes!("../../shaders/screen_ui_alpha.dxil"),
            Draw::Picture => TEXEL,
            _ if format == DXGI_FORMAT_R8_UNORM => include_bytes!("../../shaders/screen_ui_pane.dxil"),
            _ => PANE,
        };
        let signature = if draw == Draw::Panel { self.pane_signature.as_ref().ok_or("no panel signature")? } else { &self.signature };
        let mut desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(signature.clone())),
            VS: code(if pane { CORNER } else { LAID_CORNER }),
            PS: code(pixel),
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC { FillMode: D3D12_FILL_MODE_SOLID, CullMode: D3D12_CULL_MODE_NONE, ..Default::default() },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            ..Default::default()
        };
        desc.RTVFormats[0] = format;
        let blend = &mut desc.BlendState.RenderTarget[0];
        blend.RenderTargetWriteMask = D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8;
        if pane {
            // (Its colours are multiplied by how much it covers.)
            blend.BlendEnable = true.into();
            (blend.SrcBlend, blend.DestBlend, blend.BlendOp) = (D3D12_BLEND_ONE, D3D12_BLEND_INV_SRC_ALPHA, D3D12_BLEND_OP_ADD);
            (blend.SrcBlendAlpha, blend.DestBlendAlpha, blend.BlendOpAlpha) = (D3D12_BLEND_ZERO, D3D12_BLEND_ONE, D3D12_BLEND_OP_ADD);
        }
        #[cfg(test)]
        {
            let (psos, uploads) = PRESENT_CREATIONS.get();
            PRESENT_CREATIONS.set((psos + 1, uploads));
        }
        // SAFETY: a description that lives for the call, with programs of ours.
        let made = unsafe { device.CreateGraphicsPipelineState::<ID3D12PipelineState>(&desc) };
        // SAFETY: the reference it took above, once.
        unsafe { ManuallyDrop::drop(&mut desc.pRootSignature) };
        let made = made.map_err(err("the present's pipeline"))?;
        self.made.push(((format, draw), made.clone()));
        Ok(made)
    }

    /// Lays a panel over what [`Self::draw`] has drawn; its texels are at `sheet` for the card. `white`: as [`Laid::white`].
    ///
    /// # Safety
    /// The list [`Self::draw`] was called with last, still open; the sheet lives until it has run.
    unsafe fn lay(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList7,
        format: DXGI_FORMAT,
        pane: &Pane,
        sheet: u64,
        white: f32,
    ) -> Result<(), String> {
        let ([x, y], [width, height]) = (pane.at, pane.size);
        let constants = [x, y, width, height, white.to_bits(), 0, 0, 0];
        // The extra pass precedes the regular panel CBV allocation. Its constants are inline.
        let panel = if self.pane_signature.is_some()
            && format != DXGI_FORMAT_R8_UNORM
            && (!self.slots.shared || self.slots.next < SHARED_PANES)
        {
            self.pipeline(device, format, Draw::Panel)
                .and_then(|p| self.slots.put(device, &constants).map(|va| (p, va)))
                .inspect_err(|why| tracing::warn!("PC renderer: falling back to inline panel constants: {why}"))
                .ok()
        } else {
            None
        };
        let room = RECT { left: x as i32, top: y as i32, right: (x + width) as i32, bottom: (y + height) as i32 };
        // SAFETY: the caller's.
        unsafe {
            if let (Some((pipeline, va)), Some(signature)) = (panel, &self.pane_signature) {
                list.SetGraphicsRootSignature(signature);
                list.SetPipelineState(&pipeline);
                list.SetGraphicsRootConstantBufferView(0, va);
            } else {
                let pipeline = self.pipeline(device, format, Draw::InlinePanel)?;
                list.SetGraphicsRootSignature(&self.signature);
                list.SetPipelineState(&pipeline);
                list.SetGraphicsRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            }
            list.SetGraphicsRootShaderResourceView(1, sheet);
            list.RSSetScissorRects(&[room]);
            list.DrawInstanced(3, 1, 0, 0);
        }
        Ok(())
    }

    /// Draws it, a picture of the size `picture`, into `target`, a buffer as `canvas` says and of `format`. `n`: the list's place; so many more than there are:
    /// it is not the window's buffer.
    ///
    /// # Safety
    /// An open list; the pictures lie as the renderer leaves them (`layouts.rs`), and live until it has run.
    #[allow(clippy::too_many_arguments)]
    unsafe fn draw(
        &mut self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList7,
        n: u32,
        target: D3D12_CPU_DESCRIPTOR_HANDLE,
        canvas: Canvas,
        picture: [u32; 2],
        format: DXGI_FORMAT,
        laid: &Laid,
    ) -> Result<(), String> {
        const COVERED: u32 = 1;
        const UNDER_IS_PLAIN: u32 = 2;
        const OVER_IS_PLAIN: u32 = 4;
        const UNDER_IS_BRIGHT: u32 = 8;
        const OVER_IS_BRIGHT: u32 = 16;
        const IN_LIGHT: u32 = 32;
        const RENODX: u32 = 64;
        const LUT_GRADED: u32 = 128;
        let coverage = format == DXGI_FORMAT_R8_UNORM;
        let pipeline = self.pipeline(device, format, if coverage { Draw::Coverage } else { Draw::Picture })?;
        let beside_the_window = coverage || n >= IN_THE_AIR as u32;
        if !beside_the_window {
            // Both the ordinary and generated present call draw once before all their lay calls.
            self.slots.flight = n as usize;
            self.slots.next = 0;
        }
        let pair = if coverage { (2 * IN_THE_AIR) as u32 + n % IN_THE_AIR as u32 } else { n % (2 * IN_THE_AIR as u32) };
        let slot = 2 * pair;
        // SAFETY: the caller's; the slots are this list's alone.
        unsafe {
            let first = self.views.GetCPUDescriptorHandleForHeapStart().ptr;
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            for (i, part) in [Some(&laid.under), laid.over.as_ref()].into_iter().enumerate() {
                let Some(part) = part else { continue };
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: part.format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
                };
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: first + step * (slot as usize + i) };
                device.CreateShaderResourceView(part.texture, Some(&desc), at);
            }
            let bright = laid.white > 0.0;
            let mut what = 0;
            what |= match laid.under.bright {
                false if bright => UNDER_IS_PLAIN,
                true if !bright => UNDER_IS_BRIGHT,
                _ => 0,
            };
            let ui_nits = if bright { (self.renodx_ui)() } else { None };
            if ui_nits.is_some() {
                what |= RENODX;
                let graded = hdr::lut_active();
                #[cfg(test)]
                let graded = graded || self.test_lut_graded;
                if graded {
                    what |= LUT_GRADED;
                }
            }
            if let Some(over) = &laid.over {
                what |= COVERED
                    | match over.bright {
                        false if bright && laid.shines.is_some() => IN_LIGHT,
                        false if bright => OVER_IS_PLAIN,
                        true if !bright => OVER_IS_BRIGHT,
                        _ => 0,
                    };
            }
            let wanted = (self.wanted)();
            let size = canvas.picture;
            let own = laid.over.as_ref().map_or(size, |over| {
                let desc = over.texture.GetDesc();
                [desc.Width as u32, desc.Height]
            });
            let places = wanted.places(size, own);
            if !beside_the_window {
                tequila_input::interface_at(canvas.interface(places[0]));
            }
            let [fit, radar, edge] = places.map(f32::to_bits);
            let [first, last] = wanted.across(own).map(f32::to_bits);
            let [left, top] = canvas.at.map(|n| (n as f32).to_bits());
            // (Only beside an interface there is something to make black.)
            let beside = if places[0] < 1.0 && laid.over.is_some() { canvas::beside() } else { 0.0 };
            let by = picture[0] as f32 / size[0] as f32;
            let [width, height] = size.map(|n| (n as f32).to_bits());
            let times = wanted.times() * if bright { hdr::brightness() } else { 1.0 };
            let [red, green, blue] = wanted.tint(bright).map(f32::to_bits);
            let constants: [u32; TEXEL_WORDS] = [
                slot, slot + 1, what, laid.white.to_bits(), width, height, times.to_bits(), fit, radar, edge, left, top,
                by.to_bits(), beside.to_bits(), wanted.lift.to_bits(), hdr::ORDINARY.to_bits(), ui_nits.or(laid.shines).unwrap_or(0.0).to_bits(), red, green, blue,
                hdr::peak().to_bits(), first, last,
            ];
            list.SetDescriptorHeaps(&[Some(self.views.clone())]);
            list.SetGraphicsRootSignature(&self.signature);
            list.SetPipelineState(&pipeline);
            list.SetGraphicsRoot32BitConstants(0, constants.len() as u32, constants.as_ptr().cast(), 0);
            list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            list.RSSetViewports(&[D3D12_VIEWPORT { Width: canvas.size[0] as f32, Height: canvas.size[1] as f32, MaxDepth: 1.0, ..Default::default() }]);
            list.RSSetScissorRects(&[RECT { right: canvas.size[0] as i32, bottom: canvas.size[1] as i32, ..Default::default() }]);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.DrawInstanced(3, 1, 0, 0);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Pictures of the window for the test scenes
// ---------------------------------------------------------------------------

/// For whoever asked for one ([`pictures`]).
pub(super) struct Asked;

impl Shots for Asked {
    fn wants(&self, frame: u64) -> bool {
        super::capture::look(frame);
        pictures::wanted(frame)
    }

    fn photo(&self, frame: u64) -> bool {
        pictures::photo(frame)
    }

    fn take(&self, frame: u64, shot: Shot) {
        let bend = pictures::photo(frame);
        pictures::give(frame, move || Self::texels(&shot, bend));
    }

    /// (The game's Photo Mode hides its own interface, too. Our screenshot key keeps the panels.)
    fn bare(&self, frame: u64) -> bool {
        pictures::photo(frame)
    }
}

impl Asked {
    fn texels(shot: &Shot, bend: bool) -> Result<([u32; 2], Vec<u8>), String> {
        let [width, height] = shot.size.map(|n| n as usize);
        let order = if shot.format == DXGI_FORMAT_B8G8R8A8_UNORM { [2, 1, 0] } else { [0, 1, 2] };
        let texels = ordinary(shot, bend).map(|rows| {
            let rows = rows.chunks(shot.pitch).take(height).flat_map(|row| row[..4 * width].chunks_exact(4));
            rows.flat_map(|t| order.map(|c| t[c])).collect()
        });
        let why = || format!("a picture of format {} is not written down", shot.format.0);
        texels.map(|texels| (shot.size, texels)).ok_or_else(why)
    }
}

/// The picture with eight bits a colour, as an ordinary screen would show it.
#[cfg(test)]
fn plain(shot: &Shot) -> Option<Vec<u8>> {
    ordinary(shot, false)
}

/// The same; `bend`: what is brighter than white in HDR still differs, for which the brighter half gives way.
fn ordinary(shot: &Shot, bend: bool) -> Option<Vec<u8>> {
    match shot.format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM => Some(shot.rows.clone()),
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let word = |w: &[u8]| {
                let w = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
                let c = [w & 1023, w >> 10 & 1023, w >> 20 & 1023].map(|c| f64::from(c) / 1023.0);
                let [r, g, b] = if shot.white > 0.0 { dimmed(c, f64::from(shot.white), bend) } else { c }.map(|c| (c * 255.0).round() as u8);
                [r, g, b, 255]
            };
            Some(shot.rows.chunks_exact(4).flat_map(word).collect())
        }
        _ => None,
    }
}

/// Light of a picture in HDR, 1 being white, for one that has no more than that: as it is up to half of it, then bent. (Tequila's, `larp-gpu/src/capture.rs`.)
fn bent(light: f64) -> f64 {
    const KNEE: f64 = 0.5;
    if light <= KNEE { light } else { KNEE + (1.0 - KNEE) * (light - KNEE) / (1.0 - 2.0 * KNEE + light) }
}

/// A colour for a screen in HDR as an ordinary one shows it, where white is `white` nits: brighter ones are white, unless they are to `bend`.
fn dimmed(c: [f64; 3], white: f64, bend: bool) -> [f64; 3] {
    let nits = c.map(|c| {
        let p = c.powf(1.0 / 78.84375);
        10000.0 * ((p - 0.8359375).max(0.0) / (18.8515625 - 18.6875 * p)).powf(1.0 / 0.1593017578125)
    });
    // BT.2020 to BT.709.
    const NARROW: [[f64; 3]; 3] = [[1.6604910, -0.5876411, -0.0728499], [-0.1245505, 1.1328999, -0.0083494], [-0.0181508, -0.1005789, 1.1187297]];
    NARROW.map(|row| (row.iter().zip(nits).map(|(m, n)| m * n).sum::<f64>() / white).max(0.0)).map(|light| if bend { bent(light) } else { light }.min(1.0).powf(1.0 / 2.2))
}

#[test]
fn generated_pictures_are_compared_with_the_refresh_unless_switched_off() {
    // Nothing generated: always. DLSS's, in step with the screen or not: by the switch.
    assert!([false, true].into_iter().all(|hold| counts_refreshes(false, false, false, hold)));
    for (makes, loose) in [(true, false), (false, true), (true, true)] {
        assert_eq!([true, false].map(|hold| counts_refreshes(makes, false, loose, hold)), [true, false], "{makes} {loose}");
        assert!(!counts_refreshes(makes, true, loose, true), "Intel's");
    }
}

#[test]
fn a_transient_hwnd_failure_keeps_streamline_and_a_broken_window_can_retry() {
    use Hands::{Streamlines, Windows};

    for failures in 0..=3 {
        let mut tried = Vec::new();
        let mut left = false;
        let made = make_chain(Streamlines, |owner| {
            tried.push(owner);
            if tried.len() <= failures { Err("unavailable".into()) } else { Ok(owner) }
        }, |_| left = true);
        assert_eq!(tried, [Streamlines, Streamlines, Windows][..(failures + 1).min(3)]);
        assert_eq!(made.ok(), [Some(Streamlines), Some(Streamlines), Some(Windows), None][failures]);
        assert_eq!(left, failures == 2);
    }
}

#[test]
fn panel_slots_are_disjoint_across_flights_and_grow_without_a_draw_limit() {
    let mut slots = PanelSlots::default();
    let mut used = std::collections::HashSet::new();
    for flight in 0..IN_THE_AIR {
        slots.flight = flight;
        slots.next = 0;
        for _ in 0..(PANES * 2 + 1) {
            let (page, offset) = slots.slot();
            slots.next += 1;
            assert!(used.insert((page, offset)));
            assert!(offset.is_multiple_of(256) && offset + 256 <= 65536);
        }
    }
}

#[test]
fn a_panel_pipeline_can_grow_its_upload_without_replacing_a_live_page() {
    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    let mut pass = Pass::new(&gpu.device).unwrap();
    assert_eq!(pass.pane_signature.is_some(), super::dlss_inputs::says("LARP_PC_PANEL_CBV"));
    let format = DXGI_FORMAT_R8G8B8A8_UNORM;
    pass.pipeline(&gpu.device, format, Draw::InlinePanel).unwrap();
    if pass.pane_signature.is_some() {
        pass.pipeline(&gpu.device, format, Draw::Panel).unwrap();
        let mut used = std::collections::HashSet::new();
        for flight in 0..IN_THE_AIR {
            pass.slots.flight = flight;
            pass.slots.next = 0;
            for panel in 0..=PANES {
                let constants = [panel as u32, flight as u32, 1, 1, 0, 0, 0, 0];
                let address = pass.slots.put(&gpu.device, &constants).unwrap();
                assert!(address.is_multiple_of(CBV_STRIDE as u64) && used.insert(address));
            }
        }
        assert_eq!(pass.slots.pages.len(), 2);
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn chain_setup_warms_the_first_panel_and_format_changes_before_any_overlay() {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_POPUP};
    use windows::core::w;

    struct NoShots;
    impl Shots for NoShots {
        fn wants(&self, _: u64) -> bool { false }
        fn take(&self, _: u64, _: Shot) { unreachable!() }
    }
    fn hidden([w, h]: [u32; 2]) -> Option<usize> {
        // SAFETY: a hidden window of a system class on this test thread.
        unsafe { CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP, 0, 0, w as i32, h as i32, None, None, None, None) }
            .ok().map(|hwnd| hwnd.0 as usize)
    }
    fn panels(_: [u32; 2]) -> Vec<Arc<Pane>> {
        let small = Arc::new(Pane { at: [1, 1], size: [8, 8], texels: vec![0xff00_ff00; 64] });
        // More than a page of pixels, and more draws than the shared CBV strip.
        let large = Arc::new(Pane { at: [0; 2], size: [256, 128], texels: vec![0x8000_0080; 256 * 128] });
        let mut all = vec![small; SHARED_PANES + 1];
        all.push(large);
        all
    }

    let Some(gpu) = super::testgpu::Gpu::get() else { return };
    if std::env::var("TEQUILA_D3D_DEBUG").as_deref() == Ok("1") {
        gpu.device.cast::<ID3D12InfoQueue>().expect("D3D12 debug layer");
    }
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(NoShots), hidden, |_| vec![]).unwrap();
    let warm = super::dlss_inputs::says("LARP_PC_PANEL_PREWARM");
    let cbv = super::dlss_inputs::says("LARP_PC_PANEL_CBV");
    lock(&screen.0).apart = || false;
    for (i, format) in [28, 24, 87, 10, 28].into_iter().enumerate() {
        let object = 0x100 + i;
        let _texture = textures.of(object, &[3, 0, 0, 0, 256, 0, 128, 1 | 1 << 16, format, 1, 0, 0, 5, 0]).unwrap();
        let plane = Plane { token: 0, count: 1, resources: &object, part: [0; 2], colours: 0, rest: [0; 7] };
        let mut s = lock(&screen.0);
        s.over = |_| vec![];
        assert!(s.show(std::slice::from_ref(&plane), None).unwrap());
        let format = shown_as(format).unwrap();
        assert_eq!(s.chain.as_ref().unwrap().format, format);
        let has = |draw| s.pass.made.iter().any(|(key, _)| *key == (format, draw));
        assert!(has(Draw::Picture));
        if warm {
            assert_eq!(has(Draw::Panel), cbv);
            assert!(has(Draw::InlinePanel));
            assert_eq!(s.pass.made.len(), 2 + usize::from(cbv));
            assert_eq!(s.pass.slots.pages.len(), 1);
            let (page, _) = &s.pass.slots.pages[0];
            // SAFETY: both references are held by the screen.
            assert_eq!(unsafe { page.GetDesc().Width }, PANEL_PAGE as u64);
            assert_eq!(page, &s.sheets.all[0].buffer);
            if i == 0 {
                assert!(s.sheets.all[0].has.is_none());
                assert_eq!(s.pass.slots.next, 0);
            }
        } else if i == 0 {
            assert!(!has(Draw::Panel) && !has(Draw::InlinePanel));
            assert!(s.pass.slots.pages.is_empty() && s.sheets.all.is_empty());
        }
        let before = PRESENT_CREATIONS.get();
        for visible in [true, false, true] {
            s.over = if visible { panels } else { |_| vec![] };
            assert!(s.show(std::slice::from_ref(&plane), None).unwrap());
            assert!(s.whys.is_empty(), "{:?}", s.whys);
            if warm {
                assert_eq!(PRESENT_CREATIONS.get(), before, "pipeline or upload created on the presenting thread");
                assert_eq!(s.pass.slots.next, if visible && cbv { SHARED_PANES } else { 0 });
                assert_eq!(s.pass.slots.pages.len(), 1);
            } else if i == 0 {
                let (psos, uploads) = PRESENT_CREATIONS.get();
                assert!(psos > before.0 && uploads > before.1, "rollback must exercise the lazy path");
            }
        }
        s.settle().unwrap();
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }
    let window = lock(&screen.0).chain.as_ref().unwrap().window;
    drop(screen);
    // SAFETY: created on this thread and no longer used for presents.
    unsafe { DestroyWindow(HWND(window as _)) }.unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn a_frame_shown_alone_through_streamline_waits_for_no_refresh_while_dlss_is_asked_for() {
    // (Ours, Intel's, made: none of these, as for a menu or a frame with nothing to be made of.)
    assert!(paces_itself(false, false, false, true, true));
    // Streamline's buffers without DLSS's pictures, DLSS asked for with the ordinary ones, and neither: as before.
    assert!(!paces_itself(false, false, false, false, true));
    assert!(!paces_itself(false, false, false, true, false));
    assert!(!paces_itself(false, false, false, false, false));
    // Whoever generates still paces its own.
    assert!(paces_itself(true, false, false, false, false));
    assert!(paces_itself(false, true, false, false, false));
    assert!(paces_itself(false, false, true, true, true));
}

#[test]
fn borderless_frame_generation_keeps_picture_dimensions() {
    let picture = [3840, 2160];
    let meant = [1920, 1080];
    let inside = Some([3440, 1440]);
    assert_eq!(present_canvas(picture, meant, inside, true), Canvas { size: picture, picture, at: [0, 0] });
    assert_eq!(present_canvas(picture, meant, inside, false), Canvas::of(meant, inside));
}

#[cfg(test)]
#[path = "screen_tests.rs"]
pub(super) mod tests;
