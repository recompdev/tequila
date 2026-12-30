//! The window while its buffers are those of NVIDIA's Streamline ([`streamline`]). A part of [`super`].
//!
//! DLSS's pictures between the engine's are made, shown and paced by Streamline then: a frame is drawn into the window's buffer and presented once, as if
//! there were none of them ([`State::show`]), and nothing of `screen_generated.rs` is at work. On its way there Streamline is told of the frame, by the
//! thread that presents, in this order:
//!
//! 1. Reflex hears that the frame's work was sent ([`reflex::present_prepare`]): by the number it has there Streamline knows the frame ([`Through::begins`]).
//! 2. The camera, the depth, the movements and the picture without the interface, in the list that shows the frame ([`Through::records`]).
//! 3. How many pictures are to be made, which counts from the next present on: from this one ([`Through::asks`]).
//! 4. The present, between Reflex's two markers of that number.
//! 5. What came of it ([`Through::presented`]).
//!
//! A frame with nothing to be made of (a menu, a film, a load), one that somebody takes a picture of, and those under a menu of ours are shown alone:
//! DLSS's pictures are off for such a present, and the first behind it has nothing before it. `LARP_MENU_FG_PAUSE=0`: they go on under our menus.
//!
//! The rules are those of Tequila's `crates/larp-gpu/src/dlssfg.rs` and `slfg.rs` (GPL-3.0-or-later).
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

use super::super::dlss_inputs::{says, screen_opt2};
use super::super::generate::{Generator, Inputs, MOST, View};
use super::super::streamline::{Constants, Extent, Recovery, Tag, Tags};
use super::generated::copy_all;
use super::*;

/// Refusals one after the other until Streamline is left alone.
const ENOUGH: u32 = 8;
/// So many presents behind the last one with DLSS's pictures the card is through with all of them.
const THROUGH: u32 = 2 * IN_THE_AIR as u32;
// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
// Nerr 783b267 (Skodar): the fourth consecutive successfully tagged frame can enable DLSS-G.
const READY: u8 = 4;
/// Legacy delay after a missing picture with LARP_PC_FG_SAFE_RESUME=0.
const WAITS: u32 = 2;
/// The longest frame DLSS's pictures stay on behind. Streamline itself gives up waiting for the card after half a second.
const RIDDEN: std::time::Duration = std::time::Duration::from_millis(500);
/// How often the log hears how it goes.
const EVERY: std::time::Duration = std::time::Duration::from_secs(10);

/// Why a frame is shown alone although DLSS's pictures are asked for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Why {
    /// None are wanted now: a cutscene, or there are none to be had.
    Rests,
    /// Somebody takes a picture of the window.
    Looked,
    /// A menu of ours lies over it.
    Menu,
    /// Its depth, its movements or its camera are not there.
    Nothing,
    /// Reflex gave it no number.
    NoNumber,
    Behind,
    Settling,
    /// Everything is there again, but not for long enough, or the buffers are new.
    Waits,
    /// Streamline does not take it.
    Refused,
}

impl Why {
    const ALL: [Why; 9] = [Why::Rests, Why::Looked, Why::Menu, Why::Nothing, Why::NoNumber, Why::Behind, Why::Settling, Why::Waits, Why::Refused];

    fn words(self) -> &'static str {
        match self {
            Why::Rests => "none are wanted now",
            Why::Looked => "a picture of the window is taken",
            Why::Menu => "a menu is open",
            Why::Nothing => "nothing to be made of",
            Why::NoNumber => "no number of Reflex's",
            Why::Behind => "window out of focus",
            Why::Settling => "waiting for steady world frames",
            Why::Waits => "too soon after one of those, or new buffers",
            Why::Refused => "Streamline refuses",
        }
    }
}

/// What becomes of DLSS's pictures with a present.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Does {
    Makes,
    /// Explicitly turn them off on focus recovery or after a stall.
    Anew,
    Alone(Why),
}

/// What is known of a frame that is to be shown.
#[derive(Clone, Copy)]
struct Seen {
    /// So many pictures are wanted to it.
    count: u32,
    looked: bool,
    menu: bool,
    /// Its depth, its movements and its camera are there.
    whole: bool,
    numbered: bool,
    front: bool,
    /// The window is in front again, and nobody has turned them on anew.
    regained: bool,
}

/// What goes from one present to the next.
#[derive(Default)]
struct Flow {
    /// DLSS's pictures are asked for.
    asked: bool,
    /// They are not any more, and what they needed is given back so many presents from now (0: there is nothing of it).
    frees: u32,
    /// The camera of the frame before, if pictures can be made between it and the next.
    earlier: Option<View>,
    /// Completed, accepted frames of the same render and motion sizes. A swap-chain resize replaces Flow itself.
    ready_frames: u8,
    sizes: Option<[[u32; 2]; 2]>,
    pace: generate::Pace,
    recovery: Recovery,
    /// So many frames with everything are still shown alone.
    waits: u32,
    /// They stay away although nothing is wrong: the next present turns them off, the one after that on.
    anew: bool,
    /// They were on with the last present.
    on: bool,
    /// They stayed on behind a long frame, and that was the last one ([`Self::rides`]).
    rode: bool,
    /// So many presents in a row were refused something, or failed.
    refusals: u32,
    status: u32,
    tally: Tally,
    short: Short,
}

impl Flow {
    /// Whether DLSS's pictures stay on behind a frame that took `long` (none: no longer than others): it has nothing before it then, which is what the
    /// camera's reset says. Turned off, the next present is one Streamline hands over by itself, while its own thread may still have the last pictures
    /// to show: it does not wait for that thread but drops the present ("Couldn't lock the mutex on sync present"), up to all three of the warmup, and
    /// one long frame became a halt of several. `goes_on`: all else is as it was. Only one in a row: where each frame is so long they do go off.
    fn rides(&mut self, long: Option<std::time::Duration>, goes_on: bool) -> bool {
        let before = std::mem::take(&mut self.rode);
        self.rode = !before && goes_on && self.on && self.ready_frames == READY && long.is_some_and(|long| long <= RIDDEN);
        if self.rode {
            self.earlier = None;
        }
        self.rode
    }

    /// Whether DLSS's pictures stay on across an engine camera cut (`said.reset`) without turning DLSS-G off for the
    /// three-frame warmup and triggering Streamline's sync-present mutex drop (`dlfgPresent.cpp:1553`). Only when
    /// DLSS-G is already running steadily and nothing else broke: clears `earlier` so Streamline gets `reset = 1`
    /// and identity prev/curr matrices, discarding optical flow history across the cut.
    fn rides_cut(&mut self, cut: bool, goes_on: bool) -> bool {
        let kept = cut && goes_on && !self.anew && self.on && self.ready_frames == READY;
        if kept {
            self.earlier = None;
        }
        kept
    }

    /// Take the streak out of the flow until the present succeeds. An abandoned list breaks it too.
    fn start(&mut self, seen: Seen, sizes: Option<[[u32; 2]; 2]>, reset: bool, eligible: bool, safe: bool) -> Turn {
        let mut does = self.decides(seen);
        let previous = std::mem::take(&mut self.ready_frames);
        let earlier = self.earlier.take();
        let resized = std::mem::replace(&mut self.sizes, sizes) != sizes;
        let restart = reset || seen.regained || does == Does::Anew || safe && resized;
        let previous = if restart { 0 } else { previous };
        let earlier = earlier.filter(|_| !restart && (!safe || previous == READY));
        if sizes.is_some() && !eligible {
            does = Does::Alone(if seen.front { Why::Settling } else { Why::Behind });
        }
        Turn { number: 0, count: seen.count, does, recompose: false, frame: None, earlier, previous: eligible.then_some(previous), tagged: false, paired: false }
    }

    fn decides(&mut self, of: Seen) -> Does {
        let anew = std::mem::take(&mut self.anew) || of.regained;
        let alone = match of {
            Seen { count: 0, .. } => Some(Why::Rests),
            Seen { looked: true, .. } => Some(Why::Looked),
            Seen { menu: true, .. } => Some(Why::Menu),
            Seen { whole: false, .. } => Some(Why::Nothing),
            Seen { numbered: false, .. } => Some(Why::NoNumber),
            _ => None,
        };
        match alone {
            Some(why) => {
                if why == Why::Nothing {
                    self.waits = WAITS;
                }
                Does::Alone(why)
            }
            None if anew => {
                self.waits = 0;
                Does::Anew
            }
            None if self.waits > 0 => {
                self.waits -= 1;
                Does::Alone(Why::Waits)
            }
            None => Does::Makes,
        }
    }

    /// A present is over, and Streamline `refused` something of it or not. True: it does so all the time.
    fn ends(&mut self, refused: bool) -> bool {
        self.refusals = if refused { self.refusals.saturating_add(1) } else { 0 };
        self.refusals == ENOUGH
    }

    /// A present is over that DLSS's pictures were on for or not (`makes`), and Streamline says so many were shown since it was last asked: how many of
    /// them were DLSS's. (Behind presents without, it counts those too.)
    fn counts(&mut self, makes: bool, shown: u32) -> u32 {
        let before = std::mem::replace(&mut self.on, makes);
        if makes && before { shown.saturating_sub(1).min(4 * (MOST + 1)) } else { 0 }
    }
}

/// So many of the log's lines in a row had fewer pictures than asked for.
#[derive(Default)]
struct Short(u32);

impl Short {
    /// Of the presents one line is about, `on` with DLSS's pictures on had `shown` pictures where `count` are made to each. True, once: that is how it
    /// stays. (A single line may be of a moment when the player chose another number, or the pictures had just begun.)
    fn stays(&mut self, on: u32, shown: u32, count: u32) -> bool {
        const LINES: u32 = 3;
        const ENOUGH_FRAMES: u32 = 60;
        if on < ENOUGH_FRAMES {
            return false;
        }
        // (By half a picture: one of them may well be dropped now and then.)
        let short = count > 1 && f64::from(shown) / f64::from(on) < f64::from(count) + 0.5;
        self.0 = if short { self.0.saturating_add(1) } else { 0 };
        self.0 == LINES
    }
}

/// What came of the presents since the log last heard of it.
#[derive(Default)]
struct Tally {
    since: Option<Instant>,
    /// Presents with DLSS's pictures on, and how many pictures were shown with them, the engine's own too.
    on: u32,
    shown: u32,
    alone: [u32; Why::ALL.len()],
    anew: u32,
    /// Gaps between enabled frames within this sample that restarted warmup.
    stalls: u32,
    /// Those that did not ([`Flow::rides`]).
    ridden: u32,
    /// So many were asked for to each of them.
    count: u32,
}

impl Tally {
    /// Another number is asked for from this present on: the line for those before it, so that none tells of two numbers as of one.
    fn turns(&mut self, now: Instant, count: u32, status: u32) -> Option<String> {
        let before = std::mem::replace(&mut self.count, count);
        if before == count || self.on == 0 {
            return None;
        }
        let line = self.told(now, before, status);
        self.count = count;
        Some(line)
    }

    /// The line for the log, if it is time for one.
    fn said(&mut self, now: Instant, count: u32, status: u32) -> Option<String> {
        if now.saturating_duration_since(*self.since.get_or_insert(now)) < EVERY {
            return None;
        }
        Some(self.told(now, count, status))
    }

    fn told(&mut self, now: Instant, count: u32, status: u32) -> String {
        let all = std::mem::replace(self, Tally { since: Some(now), count, ..Tally::default() });
        if count > 0 && !streamline::only_generated() {
            generate::showed(count, all.on, all.shown);
        }
        let whys: Vec<_> = Why::ALL.into_iter().zip(all.alone).filter(|&(_, n)| n > 0).map(|(why, n)| format!("{n} ({})", why.words())).collect();
        let alone = if whys.is_empty() { "none".into() } else { whys.join(", ") };
        // The first enabled present drains the counter from the previous pause.
        // No consecutive enabled presents means no measurement, even at status 0.
        let result = if all.on == 0 {
            "no consecutive enabled frames".to_owned()
        } else {
            let each = f64::from(all.shown) / f64::from(all.on);
            format!("showed {each:.2} pictures to each of {} frames", all.on)
        };
        format!(
            "frame generation: Streamline {result} ({} are asked for); shown alone: {alone}; turned on anew: {}; last status {status:#x}; restarts after a stall: {}; stalls without one: {}",
            count + 1,
            all.anew,
            all.stalls,
            all.ridden
        )
    }
}

/// What goes with the window's buffers while they are Streamline's. (It goes before they do: DLSS's pictures have to be off by then.)
pub(super) struct Through {
    pub(super) panels: Panels,
    /// What the window shows, without what lies over the picture. There since Streamline was first told of a frame.
    bare: Option<ID3D12Resource>,
    /// Where its view lies.
    view: D3D12_CPU_DESCRIPTOR_HANDLE,
    /// A separate render target in the exact coordinates of the HUD-less picture.
    coverage: Option<ID3D12Resource>,
    coverage_view: D3D12_CPU_DESCRIPTOR_HANDLE,
    /// The engine's picture in a texture of ours, for Frame Warp to turn.
    own: Option<(ID3D12Resource, [u32; 2], DXGI_FORMAT)>,
    flow: Flow,
}

/// Publish a complete set at a time. A menu can be much larger than the initial
/// upload page. While the driver allocates it, keep presenting the last complete
/// set. Always publish the pending set before asking the painter for another.
#[derive(Default)]
pub(super) struct Panels {
    pub(super) shown: Vec<Arc<Pane>>,
    pending: Option<(Vec<Arc<Pane>>, Receiver<Uploaded>)>,
}

impl Panels {
    /// Those that are shown now, for a present, in the memory `before` has.
    fn lent(&self, mut before: Vec<Arc<Pane>>) -> Vec<Arc<Pane>> {
        // An empty set needs no storage, even for the first lookup of the reuse option.
        if self.shown.is_empty() || !screen_opt2() {
            return self.shown.clone();
        }
        before.clear();
        before.extend_from_slice(&self.shown);
        before
    }

    pub(super) fn ready(
        &mut self,
        sheets: &mut Vec<Sheet>,
        growth: &Growth,
        done: u64,
        painted: impl FnOnce() -> Vec<Arc<Pane>>,
    ) -> Result<Vec<Arc<Pane>>, String> {
        if self.pending.is_none() {
            let panes = painted();
            let mut missing = Vec::new();
            for pane in &panes {
                if sheets.iter().any(|s| s.holds(pane)) || missing.iter().any(|p| Arc::ptr_eq(p, pane)) {
                    continue;
                }
                // Neither the displayed set nor an earlier member of the next one may be overwritten.
                let spare = sheets.iter_mut().find(|s| {
                    s.until <= done && s.texels >= pane.texels.len() && !self.shown.iter().chain(&panes).any(|p| s.holds(p))
                });
                if let Some(s) = spare {
                    s.write(pane)?;
                } else {
                    missing.push(pane.clone());
                }
            }
            if missing.is_empty() {
                let before = std::mem::replace(&mut self.shown, panes);
                return Ok(self.lent(before));
            } else {
                self.pending = Some((panes, Sheets::request(growth, missing)?));
            }
        }
        if let Some((_, ready)) = &self.pending {
            let made = match ready.try_recv() {
                Ok(made) => made,
                Err(mpsc::TryRecvError::Empty) => return Ok(self.shown.clone()),
                Err(mpsc::TryRecvError::Disconnected) => Err("the panel upload thread stopped".into()),
            };
            let Some((panes, _)) = self.pending.take() else { return Ok(self.shown.clone()) };
            let made = made?;
            // Keep the previous set as spares for the next repaint, as well as every live list's sheets.
            sheets.retain(|s| s.offset != 0 || s.until > done || self.shown.iter().chain(&panes).any(|p| s.holds(p)));
            sheets.extend(made);
            self.shown = panes;
        }
        Ok(self.shown.clone())
    }
}

/// A present while DLSS's pictures are asked for.
pub(super) struct Turn {
    /// The frame's number for Reflex and for Streamline (0: it has none).
    pub(super) number: u64,
    count: u32,
    does: Does,
    /// Both the HUD-less image and its UI mask were accepted for this frame.
    recompose: bool,
    /// What pictures are made of, and the frame's camera; none: Streamline hears nothing of the frame.
    frame: Option<(Inputs, View)>,
    earlier: Option<View>,
    /// None while settling or out of focus. Such frames still go through Frame Warp.
    previous: Option<u8>,
    /// Set only after both Streamline calls succeed.
    tagged: bool,
    /// The window RTV has already been drawn and remains in Target, even if the proxy then refuses the tags.
    pub(super) paired: bool,
}

impl Turn {
    /// An eligible frame must have passed both calls, even when the longer warmup is disabled.
    fn decide_after_tags(&mut self, safe: bool) {
        if self.previous.is_some() && !self.tagged {
            self.does = Does::Alone(Why::Refused);
        } else if self.does == Does::Makes && (!self.tagged || safe && self.previous.is_none_or(|n| n < READY - 1)) {
            self.does = Does::Alone(Why::Waits);
        }
    }

    fn ready_frames(&self, well: bool) -> u8 {
        if well && self.tagged && self.does != Does::Alone(Why::Refused) {
            self.previous.map_or(0, |n| n.saturating_add(1).min(READY))
        } else {
            0
        }
    }

    /// Streamline is to hear of the frame.
    pub(super) fn tells(&self) -> bool {
        self.frame.is_some()
    }

    /// DLSS's pictures are shown with it.
    pub(super) fn makes(&self) -> bool {
        self.tagged && self.does == Does::Makes
    }
}

/// Don't tag textures against stale constants. A failed HUD-less draw also breaks the streak.
fn tag_frame(constants: bool, tag: impl FnOnce() -> Result<bool, String>) -> Result<(), String> {
    if !constants {
        return Err("the camera".into());
    }
    if tag()? { Ok(()) } else { Err("what the pictures are made of".into()) }
}

/// The list that shows a frame, and what is to be shown.
pub(super) struct Record<'a> {
    pub(super) device: &'a ID3D12Device,
    pub(super) list: &'a ID3D12GraphicsCommandList7,
    /// Its place.
    pub(super) n: usize,
    pub(super) pass: &'a mut Pass,
    pub(super) warp: &'a mut warp::Warp,
    /// The engine's, or what neural rendering made of it.
    pub(super) picture: Part<'a>,
    pub(super) ui: Option<Part<'a>>,
    pub(super) panes: &'a [Arc<Pane>],
    pub(super) sheets: &'a mut Sheets,
    pub(super) done: u64,
    pub(super) size: [u32; 2],
    pub(super) canvas: Canvas,
    /// The window's.
    pub(super) format: DXGI_FORMAT,
    /// As [`Laid::white`].
    pub(super) white: f32,
    /// The interface is not in the picture.
    pub(super) apart: bool,
    pub(super) keeps: &'a mut warp::Keeps,
    pub(super) holds: &'a mut Holds,
    /// Optional second output in the Streamline list. The window owns this RTV until Present.
    pub(super) target: Option<(&'a ID3D12Resource, D3D12_CPU_DESCRIPTOR_HANDLE, Option<f32>)>,
}

fn part([left, top]: [u32; 2], [width, height]: [u32; 2]) -> Extent {
    Extent { top, left, width, height }
}

/// Tag matching SDR backbuffers directly as DLSS-G HUDless to avoid an extra full-resolution copy.
/// Set `LARP_PC_DLSSG_DIRECT_HUDLESS=0` to force the legacy intermediate copy.
fn direct_hudless() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_PC_DLSSG_DIRECT_HUDLESS"))
}

/// Streamline sees the resource's native format, not the format of the SRV the window draws from.
fn matches_window(desc: D3D12_RESOURCE_DESC, format: DXGI_FORMAT, size: [u32; 2], canvas: Canvas, wanted: Wanted) -> bool {
    matches!(format, DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM)
        && canvas.at == [0, 0] && canvas.picture == size && canvas.size == size
        && wanted.exposure == 0.0 && wanted.warmth == 0.0 && wanted.lift == 0.0
        && desc.Format == format && desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Width == u64::from(size[0]) && desc.Height == size[1]
        && desc.DepthOrArraySize == 1 && desc.MipLevels == 1 && desc.SampleDesc.Count == 1
        && !desc.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
}

/// Whether nothing is made under our menus. (They are part of the window's buffer: between two pictures of one that scrolls the words would be smeared.)
fn rests_under_menus() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| says("LARP_MENU_FG_PAUSE"))
}

/// Whether the window is in front of all others. (For a moment there may be none that is.)
fn in_front(window: usize) -> bool {
    // SAFETY: a plain question.
    let first = unsafe { GetForegroundWindow() }.0 as usize;
    first == 0 || first == window
}

/// Whether presents with DLSS's pictures wait for no refresh although V-Sync is asked for: the two do not go together here.
pub(super) fn unsynced() -> bool {
    let unsynced = refresh::interval() != 0 && streamline::dlssg_vsync_supported() == Some(false);
    static SAID: std::sync::Once = std::sync::Once::new();
    if unsynced {
        SAID.call_once(|| tracing::warn!("frame generation: DLSS's pictures do not go with V-Sync here: while they are asked for the presents wait for no refresh"));
    }
    unsynced
}

impl Through {
    /// Dedicated render-target views for the HUD-less image and its mask.
    pub(super) fn new(view: D3D12_CPU_DESCRIPTOR_HANDLE, coverage_view: D3D12_CPU_DESCRIPTOR_HANDLE) -> Through {
        streamline::window_is(true);
        Through { panels: Panels::default(), bare: None, view, coverage: None, coverage_view, own: None, flow: Flow { waits: 1, ..Flow::default() } }
    }

    /// The buffers are about to be others, and the card is through with all of it.
    pub(super) fn changes(&mut self) {
        streamline::resizing();
        self.panels = Panels::default();
        (self.bare, self.own, self.coverage) = (None, None, None);
        // (The next present is told no more than that. It has nothing before it.)
        self.flow = Flow { asked: self.flow.asked, frees: self.flow.frees, waits: 1, ..Flow::default() };
    }

    /// Whether [`Self::asked`] has anything to do.
    pub(super) fn is_news(&self, asked: bool) -> bool {
        self.flow.asked != asked || self.flow.frees > 0
    }

    /// Whether DLSS's pictures are asked for: at each present, before anybody makes any. The window's turn is the caller's.
    pub(super) fn asked(&mut self, asked: bool) {
        if self.flow.asked != asked {
            self.flow = Flow { asked, waits: self.flow.waits, ..Flow::default() };
            if !asked {
                streamline::dlssg(false, 1, false);
                generate::let_go();
                self.flow.frees = THROUGH;
            }
        } else if self.flow.frees > 0 {
            self.flow.frees -= 1;
            if self.flow.frees == 0 {
                (self.bare, self.own, self.coverage) = (None, None, None);
                streamline::free();
            }
        }
    }

    /// The engine shows a frame while DLSS's pictures are asked for; its list is not recorded yet. `looked`: somebody takes a picture of the window.
    pub(super) fn begins(&mut self, request: (u32, Generator), looked: bool, window: usize) -> Turn {
        let number = reflex::present_prepare();
        let (since, stalled) = self.flow.pace.frame(Instant::now());
        let front = in_front(window);
        let regained = self.flow.recovery.focus(front);
        let safe = streamline::safe_resume();
        let count = generate::wanted_by(request).unwrap_or(0);
        let menu = rests_under_menus() && crate::panels::open();
        let taken = count > 0 && !looked && !menu;
        // (Frame Warp takes what is left. If it is off, nobody is to find it behind a later frame.)
        let (kept, dropped) = if taken || !warp::wanted() { generate::take_for_streamline() } else { (None, false) };
        let frame = kept.filter(|k| taken && k.moves).and_then(|k| k.view.map(|view| (k, view)));
        let seen = Seen { count, looked, menu, whole: frame.is_some(), numbered: number != 0, front, regained };
        let frame = frame.filter(|_| number != 0);
        let sizes = frame.as_ref().map(|(k, _)| [k.said.render, k.said.vectors_size]);
        let cut = frame.as_ref().is_some_and(|(k, _)| k.said.reset);
        // Darner 772a180 (GPL-3.0-or-later). Still draw and warp the real frame, but leave Streamline untagged until the world settles.
        let eligible = frame.is_some() && streamline::settled(front) && (!safe || front);
        let steady = safe && eligible && !dropped && !regained && sizes == self.flow.sizes;
        let kept_cut = self.flow.rides_cut(cut, streamline::keep_on_cut() && steady);
        let anew = safe && (dropped || (cut && !kept_cut));
        let goes_on = streamline::rides_stalls() && steady && !anew;
        let rides = self.flow.rides(stalled.then_some(since), goes_on);
        self.flow.tally.ridden += u32::from(rides);
        let reset = stalled && !rides || anew;
        if safe && stalled && !rides && eligible && self.flow.on && !regained && self.flow.tally.since.is_some() {
            self.flow.tally.stalls += 1;
        }
        let turn = self.flow.start(seen, sizes, reset, eligible, safe);
        if turn.does == Does::Alone(Why::NoNumber) {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!("frame generation: a frame has no number of Reflex's: Streamline makes nothing of such ones"));
        }
        Turn { number, frame, ..turn }
    }

    /// Tells Streamline of a frame that [`Turn::tells`] in the list that shows it. What is shown in the place of
    /// the picture, if anything: the same as Frame Warp turned it.
    ///
    /// # Safety
    /// As [`Pass::draw`].
    pub(super) unsafe fn records(&mut self, turn: &mut Turn, with: Record) -> Option<ID3D12Resource> {
        let (inputs, view) = turn.frame.as_ref()?;
        let Record { device, list, n, pass, warp, picture, size, canvas, format, white, apart, keeps, holds, ui, panes, sheets, done, target } = with;
        let reset = inputs.said.reset || turn.earlier.is_none();
        // The picture is turned before others are made of it, and Streamline is told how. (With black beside it nobody has said what part of the window such
        // a field is of.)
        let own = if !warp::wanted() {
            None
        } else if canvas.picture != canvas.size {
            warp::Warp::aside();
            None
        } else {
            self.own(device, size, picture.format).inspect_err(|why| tracing::debug!("Frame Warp: no picture of ours: {why}")).ok()
        };
        // SAFETY: the caller's; ours are at home, and all are kept with the list.
        let field = own.as_ref().and_then(|own| unsafe {
            copy_all(list, &[(picture.texture, own)]);
            let turned = warp::Picture { texture: own, size, format: picture.format };
            warp.before_generated(device, list, turned, inputs, view, reset, apart, keeps)
        });
        let picture = Part { texture: own.as_ref().unwrap_or(picture.texture), ..picture };
        if turn.previous.is_none() {
            holds.inputs(keeps, &inputs.copies, own.as_ref());
            return own;
        }
        // After tagging, Pass::draw only samples the direct picture as an SRV in COMMON.
        // State::show writes the back buffer and presents on the engine queue before any of
        // these textures can be written again. The flight retains them through submission.
        let direct = direct_hudless() && apart && own.is_none() && !picture.bright && white == 0.0 && picture.format == format
            // SAFETY: the caller keeps the picture alive for the list.
            && matches_window(unsafe { picture.texture.GetDesc() }, format, size, canvas, (pass.wanted)());
        let hudless = if direct { Ok(picture.texture.clone()) } else { self.bare(device, canvas.size, format) };
        let told: Result<(), String> = hudless.and_then(|bare| {
            let set = streamline::set_constants(turn.number, &Constants::of(&inputs.said, view, turn.earlier.as_ref().filter(|_| !reset)));
            // SAFETY: as above.
            tag_frame(set, || unsafe {
                // (Drawn as the window's buffer is, so that the two differ in nothing but what lies over the picture.)
                if !direct {
                    barrier(list, &bare, Use::Home, Use::Target);
                    let drawn = if let Some((buffer, view, shines)) = target {
                        let laid = Laid { under: picture, over: ui, white, shines };
                        barrier(list, buffer, Use::Shown, Use::Target);
                        let result = pass.draw_targets(device, list, n as u32, view, Some(self.view), canvas, size, format, &laid);
                        if result.is_ok() {
                            turn.paired = true;
                            static FIRST: std::sync::Once = std::sync::Once::new();
                            FIRST.call_once(|| tracing::info!("frame generation: HDR and HUD-less outputs drawn together"));
                        } else {
                            barrier(list, buffer, Use::Target, Use::Shown);
                        }
                        result
                    } else {
                        let laid = Laid { under: picture, over: None, white, shines: None };
                        pass.draw(device, list, (n + IN_THE_AIR) as u32, self.view, canvas, size, format, &laid)
                    };
                    barrier(list, &bare, Use::Target, Use::Home);
                    drawn?;
                }
                // Adapt Classic's record_cover to the native HUD transform.
                // Keep tagging a zero mask across empty frames to avoid recreating DLSS-G.
                let coverage = if streamline::wants_coverage() && white <= 0.0 && (ui.is_some() || self.coverage.is_some()) {
                    self.coverage(device, canvas.size).and_then(|mask| {
                        let masked = Laid { under: picture, over: ui, white, shines: None };
                        keeps.push(Box::new(mask.clone()));
                        barrier(list, &mask, Use::Home, Use::Target);
                        let drew = pass.draw(device, list, n as u32, self.coverage_view, canvas, size, DXGI_FORMAT_R8_UNORM, &masked)
                            .and_then(|()| {
                                for pane in panes {
                                    let sheet = Sheet::of(sheets, device, pane, done)?;
                                    pass.lay(device, list, DXGI_FORMAT_R8_UNORM, pane, sheet, 0.0)?;
                                }
                                Ok(())
                            });
                        barrier(list, &mask, Use::Target, Use::Home);
                        drew.map(|()| mask)
                    }).inspect_err(|why| streamline::skip_coverage(why)).ok()
                } else {
                    None
                };
                let copies = &inputs.copies;
                let within = part(canvas.at, canvas.picture);
                let tags = Tags {
                    depth: Tag { texture: &copies.depth, extent: part([0; 2], inputs.said.render) },
                    vectors: Tag { texture: &copies.vectors, extent: part([0; 2], inputs.said.vectors_size) },
                    hudless: Some(Tag { texture: &bare, extent: within }),
                    ui_alpha: coverage.as_ref().map(|mask| Tag { texture: mask, extent: within }),
                    distortion: field.as_ref().map(|field| Tag { texture: &field.texture, extent: part([0; 2], field.size) }),
                    window: Some(within),
                };
                let told = streamline::tag(turn.number, list, &tags);
                hold(&mut holds.bare, keeps, bare);
                if let Some(recompose) = told {
                    turn.recompose = recompose;
                    if direct {
                        static FIRST: std::sync::Once = std::sync::Once::new();
                        FIRST.call_once(|| tracing::info!("frame generation: Streamline accepted a direct HUD-less picture"));
                    }
                    Ok(true)
                } else {
                    Ok(false)
                }
            })
        });
        // Frame Warp can already have recorded reads when HUD-less setup or constants fail.
        holds.inputs(keeps, &inputs.copies, own.as_ref());
        turn.tagged = told.is_ok();
        if let Err(what) = told {
            tracing::debug!("frame generation: Streamline does not take {what} of frame {}", turn.number);
            if field.is_some() {
                // (It may be the field: the next goes without.)
                warp.refuses(size);
            }
        }
        own
    }

    /// Behind the frame's list, right before its present: how many pictures are made with it. None: they are not asked for.
    pub(super) fn asks(&mut self, turn: Option<&mut Turn>) {
        let Some(turn) = turn else {
            streamline::dlssg(false, 1, false);
            self.flow.waits = 0;
            self.flow.ready_frames = 0;
            self.flow.earlier = None;
            return;
        };
        turn.decide_after_tags(streamline::safe_resume());
        let taken = match turn.does {
            Does::Makes => {
                let count = streamline::dlssg(true, turn.count, turn.recompose);
                if count.is_none() {
                    streamline::dlssg(false, turn.count, false);
                }
                count.inspect(|&count| turn.count = count).is_some()
            }
            // (Whatever comes of it: it is told nothing else with this present.)
            Does::Anew => {
                let taken = streamline::dlssg_rearm(turn.count).is_some();
                if taken {
                    self.flow.recovery.rearmed(Instant::now());
                }
                self.flow.tally.anew += 1;
                tracing::info!("frame generation: DLSS's pictures are turned on anew{}", if taken { "" } else { ": refused" });
                taken
            }
            Does::Alone(_) => streamline::dlssg(false, turn.count.max(1), false).is_some(),
        };
        if !taken {
            turn.does = Does::Alone(Why::Refused);
        }
        if let Does::Alone(why) = turn.does {
            self.flow.recovery.pause();
            if self.flow.on {
                tracing::debug!("frame generation: a frame is shown alone: {}", why.words());
            }
        }
    }

    /// The present is over, well or not: how many pictures of DLSS's were shown with it.
    pub(super) fn presented(&mut self, turn: Option<Turn>, well: bool) -> u32 {
        let refused = turn.as_ref().is_some_and(|turn| turn.does == Does::Alone(Why::Refused));
        if self.flow.ends(refused || !well) {
            streamline::leave(&format!("{ENOUGH} frames in a row were {}", if well { "refused" } else { "not shown" }));
        }
        // Populate the capability cache after the first present even if generation is off.
        // Query at most once per present, as the call also consumes the frame count.
        let makes = well && turn.as_ref().is_some_and(Turn::makes);
        let state = if well && (makes || streamline::dlssg_vsync_supported().is_none()) { streamline::dlssg_state() } else { None };
        let Some(turn) = turn else {
            if well {
                streamline::presented(false);
            }
            return 0;
        };
        let now = Instant::now();
        self.flow.ready_frames = turn.ready_frames(well);
        let (status, shown) = state.map_or((u32::MAX, 1), |(status, shown, _)| (status, shown));
        if well {
            streamline::presented(makes && status == 0);
        }
        // (What came before says nothing of this present.)
        let known = self.flow.on;
        let generated = self.flow.counts(makes, shown);
        if self.flow.tally.count != turn.count {
            self.flow.short = Short::default();
        }
        if let Some(line) = self.flow.tally.turns(now, turn.count, self.flow.status) {
            tracing::info!("{line}");
        }
        match turn.does {
            Does::Alone(why) => self.flow.tally.alone[why as usize] += 1,
            Does::Makes if makes && known => {
                self.flow.tally.on += 1;
                self.flow.tally.shown += generated + 1;
            }
            _ => {}
        }
        if makes {
            self.flow.earlier = turn.frame.map(|(_, view)| view);
            if state.is_some() && std::mem::replace(&mut self.flow.status, status) != status {
                tracing::warn!(
                    "frame generation: Streamline's status is {status:#x} now (0: all is well; 1: the picture is too small, 2: no Reflex, 4: the format of the buffers, 8: the \
                     camera's figures, 16: nobody asked which buffer is next)"
                );
            }
            // (Without the engine's own one picture to a present is as it should be.)
            if known && !streamline::only_generated() && self.flow.recovery.stalled(shown, status, now) {
                (self.flow.anew, self.flow.earlier) = (true, None);
            }
        }
        let (on, shown) = (self.flow.tally.on, self.flow.tally.shown);
        if let Some(line) = self.flow.tally.said(now, turn.count, self.flow.status) {
            tracing::info!("{line}");
            if self.flow.short.stays(on, shown, turn.count) && !streamline::only_generated() {
                super::super::unlock::held_back(turn.count + 1);
            }
        }
        generated
    }

    fn coverage(&mut self, device: &ID3D12Device, size: [u32; 2]) -> Result<ID3D12Resource, String> {
        if let Some(mask) = &self.coverage {
            return Ok(mask.clone());
        }
        let desc = generate::plain(size, DXGI_FORMAT_R8_UNORM, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET);
        let mask = generate::texture(device, &desc)?;
        // SAFETY: dedicated RTV slot, discarded only after the queue is idle.
        unsafe { device.CreateRenderTargetView(&mask, None, self.coverage_view) };
        self.coverage = Some(mask.clone());
        Ok(mask)
    }

    /// The texture for what the window shows without what lies over the picture.
    fn bare(&mut self, device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> Result<ID3D12Resource, String> {
        if let Some(bare) = &self.bare {
            return Ok(bare.clone());
        }
        let made = generate::texture(device, &generate::plain(size, format, D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET))?;
        // SAFETY: a live texture, and a place for its view; the card is through with whatever had it.
        unsafe { device.CreateRenderTargetView(&made, None, self.view) };
        self.bare = Some(made.clone());
        Ok(made)
    }

    /// The same for the engine's picture. (Lists that still use the last have it.)
    fn own(&mut self, device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> Result<ID3D12Resource, String> {
        if let Some((own, ..)) = self.own.as_ref().filter(|own| (own.1, own.2) == (size, format)) {
            return Ok(own.clone());
        }
        let made = generate::texture(device, &generate::plain(size, format, D3D12_RESOURCE_FLAG_NONE))?;
        self.own = Some((made.clone(), size, format));
        Ok(made)
    }
}

#[cfg(test)]
impl Through {
    /// Enabled presents, pictures shown, frames alone, status, and stalls within this round that restarted the warmup and that did not.
    pub(super) fn told(&mut self) -> [u32; 6] {
        let all = std::mem::take(&mut self.flow.tally);
        [all.on, all.shown, all.alone.iter().sum(), self.flow.status, all.stalls, all.ridden]
    }
}

impl Drop for Through {
    fn drop(&mut self) {
        // (The card is through with every present: [`State::settle`].)
        streamline::resizing();
        // Chain::retire can run before the new request reaches asked(). This chain
        // will never present again, so its delayed release cannot run either.
        streamline::free();
        streamline::window_is(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Seen = Seen { count: 3, looked: false, menu: false, whole: true, numbered: true, front: true, regained: false };
    const SIZES: [[u32; 2]; 2] = [[1280, 720], [1920, 1080]];
    const WAIT: Does = Does::Alone(Why::Waits);

    // Exercise the same split between recording, setting options and presenting without loading the DLL.
    fn finish(flow: &mut Flow, mut turn: Turn, constants: bool, tags: bool, well: bool) -> Does {
        if turn.previous.is_some() {
            turn.tagged = tag_frame(constants, || {
                assert!(constants, "never call tag after a failed camera update");
                Ok(tags)
            }).is_ok();
        }
        turn.decide_after_tags(true);
        flow.ready_frames = turn.ready_frames(well);
        if turn.makes() && well {
            flow.earlier = Some(generate::tests::view_at(3.0));
        }
        turn.does
    }

    fn valid(flow: &mut Flow) -> Does {
        let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
        finish(flow, turn, true, true, true)
    }

    fn warm_up(flow: &mut Flow) {
        for expected in [WAIT, WAIT, WAIT, Does::Makes] {
            let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
            assert!(turn.earlier.is_none(), "even the first enabled frame must set reset");
            assert_eq!(finish(flow, turn, true, true, true), expected);
        }
        let next = flow.start(WHOLE, Some(SIZES), false, true, true);
        assert!(next.earlier.is_some());
        assert_eq!(finish(flow, next, true, true, true), Does::Makes);
    }

    #[test]
    fn a_slow_panel_upload_never_blocks_streamline_or_drops_a_painted_set() {
        let Some(gpu) = super::super::super::testgpu::Gpu::get() else { return };
        let mut slots = PanelSlots::default();
        let mut sheets = Sheets::default();
        slots.prewarm(&gpu.device, &mut sheets).unwrap();
        let mut panels = Panels::default();
        // Hold the allocation request indefinitely on the test thread.
        let (growth, jobs) = mpsc::channel();
        let hud = Arc::new(Pane { size: [64, 32], at: [0; 2], texels: vec![0xff00_ff00; 64 * 32] });
        let menu = Arc::new(Pane { size: [320, 180], at: [0; 2], texels: vec![0x8000_0080; 320 * 180] });
        let shown = panels.ready(&mut sheets.all, &growth, 0, || vec![hud.clone()]).unwrap();
        assert!(Arc::ptr_eq(&shown[0], &hud));
        let at = Sheet::of(&mut sheets, &gpu.device, &hud, 0).unwrap();
        // SAFETY: one live upload page with the sheet behind all the CBVs.
        assert_eq!(at, unsafe { slots.pages[0].0.GetGPUVirtualAddress() } + SHEET_OFFSET as u64);
        sheets.all[0].until = 1;
        let shown = panels.ready(&mut sheets.all, &growth, 0, || vec![menu.clone(), hud.clone()]).unwrap();
        assert_eq!(shown.len(), 1);
        let (requested, send) = jobs.try_recv().unwrap();
        assert_eq!(requested.len(), 1);
        assert!(Arc::ptr_eq(&requested[0], &menu));
        for _ in 0..100 {
            let shown = panels.ready(&mut sheets.all, &growth, 1, || unreachable!()).unwrap();
            assert_eq!(shown.len(), 1);
            assert!(Arc::ptr_eq(&shown[0], &hud));
        }
        let made = Sheets::request(sheets.growth.as_ref().unwrap(), requested).unwrap().recv().unwrap();
        send.send(made).unwrap();
        let shown = panels.ready(&mut sheets.all, &growth, 1, || unreachable!()).unwrap();
        assert_eq!(shown.len(), 2);
        assert!(Arc::ptr_eq(&shown[0], &menu) && Arc::ptr_eq(&shown[1], &hud));
        assert!(shown.iter().all(|p| sheets.all.iter().any(|s| s.holds(p))));
        assert!(panels.ready(&mut sheets.all, &growth, 1, Vec::new).unwrap().is_empty());
        assert!(jobs.try_recv().is_err());
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn four_accepted_frames_after_every_interruption() {
        let mut flow = Flow::default();
        warm_up(&mut flow);
        for (seen, why) in [
            (Seen { count: 0, ..WHOLE }, Why::Rests),
            (Seen { menu: true, ..WHOLE }, Why::Menu),
            (Seen { looked: true, ..WHOLE }, Why::Looked),
            (Seen { whole: false, ..WHOLE }, Why::Nothing),
            (Seen { numbered: false, ..WHOLE }, Why::NoNumber),
        ] {
            let turn = flow.start(seen, None, false, false, true);
            assert_eq!(finish(&mut flow, turn, true, true, true), Does::Alone(why));
            assert_eq!(flow.ready_frames, 0);
            warm_up(&mut flow);
        }
        for _ in 0..100_000 {
            assert_eq!(valid(&mut flow), Does::Makes);
        }
        assert_eq!(flow.ready_frames, READY);
    }

    #[test]
    fn untagged_settle_frames_and_abandoned_lists_never_count() {
        let mut flow = Flow::default();
        for _ in 0..20 {
            let turn = flow.start(WHOLE, Some(SIZES), false, false, true);
            assert_eq!(finish(&mut flow, turn, true, true, true), Does::Alone(Why::Settling));
            assert_eq!(flow.ready_frames, 0);
        }
        warm_up(&mut flow);
        let _abandoned = flow.start(WHOLE, Some(SIZES), false, true, true);
        warm_up(&mut flow);
        let mut skipped = flow.start(WHOLE, Some(SIZES), false, true, true);
        skipped.decide_after_tags(true);
        assert_eq!(skipped.does, Does::Alone(Why::Refused));
        assert!(!skipped.makes());
        warm_up(&mut flow);
    }

    #[test]
    fn focus_stalls_and_input_resizes_start_a_fresh_streak() {
        let mut flow = Flow::default();
        warm_up(&mut flow);
        for (regained, reset, sizes) in [
            (true, false, SIZES),
            (false, true, SIZES),
            (false, false, [[960, 540], SIZES[1]]),
            (false, false, [SIZES[0], [1280, 720]]),
        ] {
            let turn = flow.start(Seen { regained, ..WHOLE }, Some(sizes), reset, true, true);
            assert!(turn.earlier.is_none());
            assert_eq!(finish(&mut flow, turn, true, true, true), if regained { Does::Anew } else { WAIT });
            assert_eq!(flow.ready_frames, 1);
            for expected in [WAIT, WAIT, Does::Makes] {
                let turn = flow.start(WHOLE, Some(sizes), false, true, true);
                assert!(turn.earlier.is_none());
                assert_eq!(finish(&mut flow, turn, true, true, true), expected);
            }
        }
    }

    #[test]
    fn one_long_frame_keeps_the_pictures_on_with_nothing_before_it() {
        let long = Some(std::time::Duration::from_millis(130));
        let ready = || {
            let mut flow = Flow::default();
            warm_up(&mut flow);
            flow.on = true;
            flow
        };
        let mut flow = ready();
        assert!(!flow.rides(None, true) && flow.earlier.is_some(), "an ordinary frame keeps the one before it");
        assert!(flow.rides(long, true));
        let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
        assert!(turn.earlier.is_none(), "the camera is told of a reset");
        assert_eq!(finish(&mut flow, turn, true, true, true), Does::Makes, "no present goes without them");
        // The next has that one before it, and the one after may be long again.
        assert!(!flow.rides(None, true));
        let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
        assert!(turn.earlier.is_some());
        assert_eq!(finish(&mut flow, turn, true, true, true), Does::Makes);
        assert!(flow.rides(long, true));
        // Two on end, one too long, one with anything else about it, and one before they were on: as ever.
        assert!(!flow.rides(long, true));
        assert!(!ready().rides(Some(RIDDEN + std::time::Duration::from_millis(1)), true));
        assert!(!ready().rides(long, false));
        assert!(!Flow { on: false, ..ready() }.rides(long, true));
        assert!(!Flow { ready_frames: READY - 1, ..ready() }.rides(long, true));
        // What refuses its camera or its tags is still shown alone, and starts the streak anew.
        let mut flow = ready();
        assert!(flow.rides(long, true));
        let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
        assert_eq!(finish(&mut flow, turn, false, true, true), Does::Alone(Why::Refused));
        warm_up(&mut flow);
    }

    #[test]
    fn a_camera_cut_keeps_the_pictures_on_with_a_history_reset() {
        let ready = || {
            let mut flow = Flow::default();
            warm_up(&mut flow);
            flow.on = true;
            flow
        };
        let mut flow = ready();
        assert!(!flow.rides_cut(false, true) && flow.earlier.is_some());
        assert!(flow.rides_cut(true, true));
        assert!(flow.earlier.is_none());
        let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
        assert!(turn.earlier.is_none(), "cut frame must send reset = 1 and identity matrices");
        assert_eq!(finish(&mut flow, turn, true, true, true), Does::Makes);
        assert_eq!(flow.ready_frames, READY);

        // Following frame resumes normal motion history.
        let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
        assert!(turn.earlier.is_some());
        assert_eq!(finish(&mut flow, turn, true, true, true), Does::Makes);

        // Consecutive camera cuts both stay active without dropping to warmup.
        for _ in 0..2 {
            assert!(flow.rides_cut(true, true));
            let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
            assert!(turn.earlier.is_none());
            assert_eq!(finish(&mut flow, turn, true, true, true), Does::Makes);
            assert_eq!(flow.ready_frames, READY);
        }

        // Opt-out, not yet on, incomplete warmup, or pending watchdog re-arm all refuse.
        assert!(!ready().rides_cut(true, false));
        assert!(!Flow { on: false, ..ready() }.rides_cut(true, true));
        assert!(!Flow { ready_frames: READY - 1, ..ready() }.rides_cut(true, true));
        assert!(!Flow { anew: true, ..ready() }.rides_cut(true, true));

        // A cut whose constants or tags fail still falls back and restarts warmup.
        for (constants, tags) in [(false, true), (true, false)] {
            let mut flow = ready();
            assert!(flow.rides_cut(true, true));
            let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
            assert_eq!(finish(&mut flow, turn, constants, tags, true), Does::Alone(Why::Refused));
            assert_eq!(flow.ready_frames, 0);
            warm_up(&mut flow);
        }
    }

    #[test]
    fn a_refused_camera_or_tag_breaks_warmup_and_active_generation() {
        assert!(tag_frame(true, || Err("draw failed".into())).is_err());
        for accepted in [0, 1, 3, 4, 7] {
            for (constants, tags) in [(false, true), (true, false), (false, false)] {
                let mut flow = Flow::default();
                for _ in 0..accepted {
                    valid(&mut flow);
                }
                let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
                assert_eq!(finish(&mut flow, turn, constants, tags, true), Does::Alone(Why::Refused));
                assert_eq!(flow.ready_frames, 0);
                warm_up(&mut flow);
            }
        }
    }

    #[test]
    fn a_failed_present_or_options_call_loses_the_streak() {
        let mut flow = Flow::default();
        for _ in 0..3 {
            valid(&mut flow);
        }
        let turn = flow.start(WHOLE, Some(SIZES), false, true, true);
        finish(&mut flow, turn, true, true, false);
        warm_up(&mut flow);
        let mut turn = flow.start(WHOLE, Some(SIZES), false, true, true);
        turn.tagged = true;
        turn.does = Does::Alone(Why::Refused);
        assert_eq!(turn.ready_frames(true), 0);
        warm_up(&mut flow);
    }

    #[test]
    fn opting_out_keeps_the_old_delay_but_still_requires_tags() {
        let mut flow = Flow::default();
        flow.decides(Seen { whole: false, ..WHOLE });
        for expected in [WAIT, WAIT, Does::Makes] {
            let mut turn = flow.start(WHOLE, Some(SIZES), false, true, false);
            turn.tagged = true;
            turn.decide_after_tags(false);
            assert_eq!(turn.does, expected);
        }
        let mut turn = flow.start(WHOLE, Some(SIZES), false, true, false);
        turn.decide_after_tags(false);
        assert_eq!(turn.does, Does::Alone(Why::Refused));
    }

    #[test]
    fn direct_tag_requires_the_same_native_sdr_picture() {
        let size = [1920, 1080];
        let canvas = Canvas { size, picture: size, at: [0; 2] };
        let wanted = Wanted { exposure: 0.0, warmth: 0.0, lift: 0.0, scale: 1.0, at_edge: false, radar: false, zone: 1.0 };
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: 1920, Height: 1080, MipLevels: 1, DepthOrArraySize: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Format: format, ..Default::default()
        };
        assert!(matches_window(desc, format, size, canvas, wanted));
        for other in [DXGI_FORMAT_R8G8B8A8_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_FORMAT_R10G10B10A2_UNORM] {
            let resource = D3D12_RESOURCE_DESC { Format: other, ..desc };
            assert!(!matches_window(resource, format, size, canvas, wanted));
            assert!(!matches_window(resource, other, size, canvas, wanted));
        }
        assert!(!matches_window(desc, format, size, Canvas { at: [0, 1], ..canvas }, wanted));
        assert!(!matches_window(desc, format, size, Canvas { picture: [1920, 960], ..canvas }, wanted));
        assert!(!matches_window(desc, format, size, canvas, Wanted { exposure: 1.0, ..wanted }));
        assert!(!matches_window(desc, format, size, canvas, Wanted { warmth: -0.2, ..wanted }));
        assert!(!matches_window(desc, format, size, canvas, Wanted { lift: 0.1, ..wanted }));
    }

    #[test]
    fn a_frame_with_everything_has_pictures_and_any_other_is_shown_alone() {
        let does = |seen| Flow::default().decides(seen);
        assert_eq!(does(WHOLE), Does::Makes);
        for (seen, why) in [
            (Seen { count: 0, looked: true, menu: true, whole: false, ..WHOLE }, Why::Rests),
            (Seen { looked: true, menu: true, whole: false, ..WHOLE }, Why::Looked),
            (Seen { menu: true, whole: false, regained: true, ..WHOLE }, Why::Menu),
            (Seen { whole: false, regained: true, ..WHOLE }, Why::Nothing),
            (Seen { numbered: false, ..WHOLE }, Why::NoNumber),
        ] {
            assert_eq!(does(seen), Does::Alone(why));
        }
    }

    #[test]
    fn behind_a_frame_without_anything_the_next_two_wait() {
        let mut flow = Flow::default();
        let mut of = |whole| flow.decides(Seen { whole, ..WHOLE });
        let (nothing, waits) = (Does::Alone(Why::Nothing), Does::Alone(Why::Waits));
        assert_eq!([of(true), of(false), of(true), of(true), of(true)], [Does::Makes, nothing, waits, waits, Does::Makes]);
        // With and without in turn: Streamline is told nothing new.
        assert!((0..10).all(|i| of(i % 2 == 1) == if i % 2 == 1 { waits } else { nothing }));
        // A menu or a picture of the window is over when it is over.
        assert_eq!([flow.decides(Seen { menu: true, ..WHOLE }), flow.decides(WHOLE)], [Does::Alone(Why::Menu), waits]);
        assert_eq!([(); 4].map(|()| flow.decides(WHOLE)), [Does::Makes; 4]);
        assert_eq!([flow.decides(Seen { looked: true, ..WHOLE }), flow.decides(WHOLE)], [Does::Alone(Why::Looked), Does::Makes]);
    }

    #[test]
    fn a_window_that_is_in_front_again_has_them_turned_on_anew_at_once() {
        let mut flow = Flow { waits: 2, ..Flow::default() };
        assert_eq!(flow.decides(Seen { regained: true, ..WHOLE }), Does::Anew);
        assert_eq!(flow.decides(WHOLE), Does::Makes, "nothing waits any more");
        // Where they stay away: once, and not where they are off anyway.
        flow.anew = true;
        assert_eq!([flow.decides(WHOLE), flow.decides(WHOLE)], [Does::Anew, Does::Makes]);
        flow.anew = true;
        assert_eq!([flow.decides(Seen { menu: true, ..WHOLE }), flow.decides(WHOLE)], [Does::Alone(Why::Menu), Does::Makes]);
    }

    #[test]
    fn only_what_was_shown_since_the_last_present_with_pictures_counts() {
        let mut flow = Flow::default();
        // (A hundred presents of a menu are in the first answer.)
        assert_eq!([flow.counts(true, 101), flow.counts(true, 4), flow.counts(true, 1), flow.counts(true, 0)], [0, 3, 0, 0]);
        assert_eq!([flow.counts(false, 1), flow.counts(true, 9), flow.counts(true, 2)], [0, 0, 1]);
        assert_eq!(flow.counts(true, u32::MAX), 16, "no such number is taken at its word");
    }

    #[test]
    fn streamline_is_left_alone_after_refusals_one_after_the_other() {
        let mut flow = Flow::default();
        assert!((0..96).all(|i| !flow.ends(i % 8 != 7)), "seven in a row");
        assert!((1..ENOUGH).all(|_| !flow.ends(true)) && flow.ends(true));
        assert!(!flow.ends(true), "it is said once");
    }

    #[test]
    fn the_log_hears_every_ten_seconds_how_many_pictures_were_shown() {
        let (mut tally, start) = (Tally::default(), Instant::now());
        assert_eq!(tally.said(start, 3, 0), None);
        (tally.on, tally.shown, tally.anew) = (100, 398, 1);
        tally.alone[Why::Menu as usize] = 2;
        tally.alone[Why::Nothing as usize] = 7;
        assert_eq!(tally.said(start + EVERY / 2, 3, 0), None);
        let said = tally.said(start + EVERY, 3, 0).expect("ten seconds");
        assert!(said.contains("3.98 pictures to each of 100 frames (4 are asked for)") && said.contains("alone: 2 (a menu is open), 7 (nothing to be made of);") && said.contains("anew: 1; last status 0x0"), "{said}");
        assert_eq!((tally.on, tally.shown, tally.alone, tally.anew), (0, 0, [0; Why::ALL.len()], 0));
        assert!(tally.said(start + 2 * EVERY, 1, 2).expect("ten more").contains("alone: none; turned on anew: 0; last status 0x2"));
    }

    #[test]
    fn fewer_pictures_than_asked_for_are_told_of_once_they_stay() {
        let mut short = Short::default();
        // An RTX 3060's lines: 3x was asked for, and 2.00 shown to each. A line of a few frames says nothing either way.
        let lines = [(0, 0), (144, 288), (126, 252), (12, 24), (168, 336), (232, 464), (240, 480)];
        assert_eq!(lines.map(|(on, shown)| short.stays(on, shown, 2)), [false, false, false, false, true, false, false]);
        // As many as asked for, or nearly, and 2x: nothing.
        let mut short = Short::default();
        for (on, shown, count) in [(100, 300, 2), (100, 270, 2), (100, 390, 3), (100, 200, 1), (100, 150, 1)].repeat(3) {
            assert!(!short.stays(on, shown, count), "{shown} of {on}, {count}");
        }
        // One good line between them, and it begins anew.
        assert_eq!([200, 200, 300, 200, 200, 200].map(|shown| short.stays(100, shown, 2)), [false, false, false, false, false, true]);
    }

    #[test]
    fn a_background_interval_has_no_generation_sample_and_recovers_on_focus() {
        let mut flow = Flow::default();
        let start = Instant::now();
        warm_up(&mut flow);
        flow.tally.said(start, 1, 0);
        for _ in 0..300 {
            let seen = Seen { count: 1, front: false, regained: flow.recovery.focus(false), ..WHOLE };
            let turn = flow.start(seen, Some(SIZES), false, false, true);
            assert_eq!(finish(&mut flow, turn, true, true, true), Does::Alone(Why::Behind));
            flow.tally.alone[Why::Behind as usize] += 1;
        }
        let said = flow.tally.said(start + EVERY, 1, 0).expect("ten seconds");
        assert!(said.contains("no consecutive enabled frames") && said.contains("300 (window out of focus)"), "{said}");
        assert!(!said.contains("0.00 pictures"));
        let seen = Seen { count: 1, regained: flow.recovery.focus(true), ..WHOLE };
        let turn = flow.start(seen, Some(SIZES), false, true, true);
        assert_eq!(finish(&mut flow, turn, true, true, true), Does::Anew);
        flow.recovery.rearmed(start + EVERY);
        assert_eq!([(); 3].map(|_| valid(&mut flow)), [WAIT, WAIT, Does::Makes]);
    }

    #[test]
    fn the_log_does_not_mix_what_was_shown_at_2x_and_at_3x() {
        let (mut tally, start) = (Tally::default(), Instant::now());
        assert!(tally.turns(start, 1, 0).is_none() && tally.said(start, 1, 0).is_none(), "the first there is");
        (tally.on, tally.shown) = (100, 200);
        assert_eq!(tally.turns(start + EVERY / 4, 1, 0), None);
        let said = tally.turns(start + EVERY / 2, 2, 0).expect("another number");
        assert!(said.contains("2.00 pictures to each of 100 frames (2 are asked for)"), "{said}");
        (tally.on, tally.shown) = (50, 150);
        assert_eq!((tally.turns(start + EVERY, 2, 0), tally.said(start + EVERY, 2, 0)), (None, None), "ten seconds from then on");
        let said = tally.said(start + EVERY * 2, 2, 0).expect("they are over");
        assert!(said.contains("3.00 pictures to each of 50 frames (3 are asked for)"), "{said}");
        // Nothing was shown with any: no line for that.
        assert_eq!(tally.turns(start + EVERY * 2, 3, 0), None);
    }

    #[test]
    fn each_reason_has_its_place_in_the_count() {
        assert!(Why::ALL.iter().enumerate().all(|(i, &why)| why as usize == i));
    }

    #[test]
    fn a_part_of_the_window_is_said_from_its_upper_left_corner() {
        // 2560 x 1440 in a window as wide as 32:9.
        let canvas = Canvas::of([2560, 1440], Some([5120, 1440]));
        assert_eq!((canvas.size, canvas.at), ([5120, 1440], [1280, 0]));
        assert_eq!(part(canvas.at, canvas.picture), Extent { top: 0, left: 1280, width: 2560, height: 1440 });
    }
}
