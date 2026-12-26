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

use super::super::dlss_inputs::says;
use super::super::generate::{Generator, Inputs, MOST, View};
use super::super::streamline::{Constants, Extent, Recovery, Tag, Tags};
use super::generated::copy_all;
use super::*;

/// `LARP_PC_DLSSG_DIRECT_HUDLESS=0`: always render into `bare` before tagging `BUFFER_HUDLESS`.
fn direct_hudless_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PC_DLSSG_DIRECT_HUDLESS").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")))
}

/// Refusals one after the other until Streamline is left alone.
const ENOUGH: u32 = 8;
/// So many presents behind the last one with DLSS's pictures the card is through with all of them.
const THROUGH: u32 = 2 * IN_THE_AIR as u32;
/// So many frames have to come with everything, one after the other, until pictures are made again: in a film or a game of cards they come with and without
/// it in turn, and Streamline was told something else at each.
const WAITS: u32 = 2;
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
    /// Everything is there again, but not for long enough, or the buffers are new.
    Waits,
    /// Streamline does not take it.
    Refused,
}

impl Why {
    const ALL: [Why; 7] = [Why::Rests, Why::Looked, Why::Menu, Why::Nothing, Why::NoNumber, Why::Waits, Why::Refused];

    fn words(self) -> &'static str {
        match self {
            Why::Rests => "none are wanted now",
            Why::Looked => "a picture of the window is taken",
            Why::Menu => "a menu is open",
            Why::Nothing => "nothing to be made of",
            Why::NoNumber => "no number of Reflex's",
            Why::Waits => "too soon after one of those, or new buffers",
            Why::Refused => "Streamline refuses",
        }
    }
}

/// What becomes of DLSS's pictures with a present.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Does {
    Makes,
    /// They are turned off, for the next present to turn them on again.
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
    pace: generate::Pace,
    recovery: Recovery,
    /// So many frames with everything are still shown alone.
    waits: u32,
    /// They stay away although nothing is wrong: the next present turns them off, the one after that on.
    anew: bool,
    /// They were on with the last present.
    on: bool,
    /// So many presents in a row were refused something, or failed.
    refusals: u32,
    status: u32,
    tally: Tally,
}

impl Flow {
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
        self.refusals = if refused { self.refusals + 1 } else { 0 };
        self.refusals == ENOUGH
    }

    /// A present is over that DLSS's pictures were on for or not (`makes`), and Streamline says so many were shown since it was last asked: how many of
    /// them were DLSS's. (Behind presents without, it counts those too.)
    fn counts(&mut self, makes: bool, shown: u32) -> u32 {
        let before = std::mem::replace(&mut self.on, makes);
        if makes && before { shown.saturating_sub(1).min(4 * (MOST + 1)) } else { 0 }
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
}

impl Tally {
    /// The line for the log, if it is time for one.
    fn said(&mut self, now: Instant, count: u32, status: u32) -> Option<String> {
        if now.saturating_duration_since(*self.since.get_or_insert(now)) < EVERY {
            return None;
        }
        let all = std::mem::replace(self, Tally { since: Some(now), ..Tally::default() });
        let whys: Vec<_> = Why::ALL.into_iter().zip(all.alone).filter(|&(_, n)| n > 0).map(|(why, n)| format!("{n} ({})", why.words())).collect();
        let alone = if whys.is_empty() { "none".into() } else { whys.join(", ") };
        let each = f64::from(all.shown) / f64::from(all.on.max(1));
        Some(format!(
            "frame generation: Streamline showed {each:.2} pictures to each of {} frames ({} are asked for); shown alone: {alone}; turned on anew: {}; status {status:#x}",
            all.on,
            count + 1,
            all.anew
        ))
    }
}

/// What goes with the window's buffers while they are Streamline's. (It goes before they do: DLSS's pictures have to be off by then.)
pub(super) struct Through {
    /// What the window shows, without what lies over the picture. There since Streamline was first told of a frame.
    bare: Option<ID3D12Resource>,
    /// Where its view lies.
    view: D3D12_CPU_DESCRIPTOR_HANDLE,
    /// The engine's picture in a texture of ours, for Frame Warp to turn.
    own: Option<(ID3D12Resource, [u32; 2], DXGI_FORMAT)>,
    flow: Flow,
}

/// A present while DLSS's pictures are asked for.
pub(super) struct Turn {
    /// The frame's number for Reflex and for Streamline (0: it has none).
    pub(super) number: u64,
    count: u32,
    does: Does,
    /// What pictures are made of, and the frame's camera; none: Streamline hears nothing of the frame.
    frame: Option<(Inputs, View)>,
    earlier: Option<View>,
}

impl Turn {
    /// Streamline is to hear of the frame.
    pub(super) fn tells(&self) -> bool {
        self.frame.is_some()
    }

    /// DLSS's pictures are shown with it.
    pub(super) fn makes(&self) -> bool {
        self.does == Does::Makes
    }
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
    pub(super) size: [u32; 2],
    pub(super) canvas: Canvas,
    /// The window's.
    pub(super) format: DXGI_FORMAT,
    /// As [`Laid::white`].
    pub(super) white: f32,
    /// The interface is not in the picture.
    pub(super) apart: bool,
    pub(super) keeps: &'a mut warp::Keeps,
}

fn part([left, top]: [u32; 2], [width, height]: [u32; 2]) -> Extent {
    Extent { top, left, width, height }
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
    /// `view`: a place for one in the heap of the window's.
    pub(super) fn new(view: D3D12_CPU_DESCRIPTOR_HANDLE) -> Through {
        streamline::window_is(true);
        Through { bare: None, view, own: None, flow: Flow { waits: 1, ..Flow::default() } }
    }

    /// The buffers are about to be others, and the card is through with all of it.
    pub(super) fn changes(&mut self) {
        streamline::resizing();
        (self.bare, self.own) = (None, None);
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
                streamline::dlssg(false, 1);
                generate::let_go();
                self.flow.frees = THROUGH;
            }
        } else if self.flow.frees > 0 {
            self.flow.frees -= 1;
            if self.flow.frees == 0 {
                (self.bare, self.own) = (None, None);
                streamline::free();
            }
        }
    }

    /// The engine shows a frame while DLSS's pictures are asked for; its list is not recorded yet. `looked`: somebody takes a picture of the window.
    pub(super) fn begins(&mut self, request: (u32, Generator), looked: bool, window: usize) -> Turn {
        let number = reflex::present_prepare();
        let (_, stalled) = self.flow.pace.frame(Instant::now());
        let regained = self.flow.recovery.focus(in_front(window));
        // (Whatever ends this early leaves the next frame without one before it.)
        let earlier = self.flow.earlier.take().filter(|_| !stalled && !regained);
        let count = generate::wanted_by(request).unwrap_or(0);
        let menu = rests_under_menus() && crate::panels::open();
        let taken = count > 0 && !looked && !menu;
        // (Frame Warp takes what is left. If it is off, nobody is to find it behind a later frame.)
        let kept = if taken || !warp::wanted() { generate::take() } else { None };
        let frame = kept.filter(|k| taken && k.moves).and_then(|k| k.view.map(|view| (k, view)));
        let does = self.flow.decides(Seen { count, looked, menu, whole: frame.is_some(), numbered: number != 0, regained });
        if does == Does::Alone(Why::NoNumber) {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!("frame generation: a frame has no number of Reflex's: Streamline makes nothing of such ones"));
        }
        Turn { number, count, does, frame: frame.filter(|_| number != 0), earlier }
    }

    /// Tells Streamline of a frame that [`Turn::tells`], in the list that shows it, before the window's buffer is drawn into. What is shown in the place of
    /// the picture, if anything: the same as Frame Warp turned it.
    ///
    /// # Safety
    /// As [`Pass::draw`].
    pub(super) unsafe fn records(&mut self, turn: &mut Turn, with: Record) -> Option<ID3D12Resource> {
        let (inputs, view) = turn.frame.as_ref()?;
        let Record { device, list, n, pass, warp, picture, size, canvas, format, white, apart, keeps } = with;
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
        let within = part(canvas.at, canvas.picture);
        let direct = direct_hudless_on()
            && apart
            && canvas.picture == canvas.size
            && canvas.at == [0, 0]
            && size == canvas.size
            && picture.format == format
            && matches!(format, DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM);
        let told: Result<(), String> = if direct {
            if !streamline::set_constants(turn.number, &Constants::of(&inputs.said, view, turn.earlier.as_ref().filter(|_| !reset))) {
                Err("the camera".into())
            } else {
                let copies = &inputs.copies;
                let tags = Tags {
                    depth: Tag { texture: &copies.depth, extent: part([0; 2], inputs.said.render) },
                    vectors: Tag { texture: &copies.vectors, extent: part([0; 2], inputs.said.vectors_size) },
                    hudless: Some(Tag { texture: picture.texture, extent: within }),
                    distortion: field.as_ref().map(|field| Tag { texture: &field.texture, extent: part([0; 2], field.size) }),
                    window: Some(within),
                };
                // SAFETY: caller's list; resources live in `keeps`.
                let told = unsafe { streamline::tag(turn.number, list, &tags) };
                keeps.push(Box::new((copies.clone(), picture.texture.clone())));
                if told { Ok(()) } else { Err("what the pictures are made of".into()) }
            }
        } else {
            self.bare(device, canvas.size, format).and_then(|bare| {
                if !streamline::set_constants(turn.number, &Constants::of(&inputs.said, view, turn.earlier.as_ref().filter(|_| !reset))) {
                    return Err("the camera".into());
                }
                // SAFETY: as above.
                unsafe {
                    // (Drawn as the window's buffer is, so that the two differ in nothing but what lies over the picture.)
                    barrier(list, &bare, Use::Home, Use::Target);
                    let laid = Laid { under: picture, over: None, white, shines: None };
                    let drawn = pass.draw(device, list, (n + IN_THE_AIR) as u32, self.view, canvas, size, format, &laid);
                    barrier(list, &bare, Use::Target, Use::Home);
                    drawn?;
                    let copies = &inputs.copies;
                    let tags = Tags {
                        depth: Tag { texture: &copies.depth, extent: part([0; 2], inputs.said.render) },
                        vectors: Tag { texture: &copies.vectors, extent: part([0; 2], inputs.said.vectors_size) },
                        hudless: Some(Tag { texture: &bare, extent: within }),
                        distortion: field.as_ref().map(|field| Tag { texture: &field.texture, extent: part([0; 2], field.size) }),
                        window: Some(within),
                    };
                    let told = streamline::tag(turn.number, list, &tags);
                    keeps.push(Box::new((copies.clone(), bare.clone())));
                    if told { Ok(()) } else { Err("what the pictures are made of".into()) }
                }
            })
        };
        keeps.push(Box::new(own.clone()));
        if let Err(what) = told {
            tracing::debug!("frame generation: Streamline does not take {what} of frame {}", turn.number);
            if field.is_some() {
                // (It may be the field: the next goes without.)
                warp.refuses(size);
            }
            turn.does = Does::Alone(Why::Refused);
        }
        own
    }

    /// Behind the frame's list, right before its present: how many pictures are made with it. None: they are not asked for.
    pub(super) fn asks(&mut self, turn: Option<&mut Turn>) {
        let Some(turn) = turn else {
            streamline::dlssg(false, 1);
            self.flow.waits = 0;
            return;
        };
        let taken = match turn.does {
            Does::Makes => {
                let count = streamline::dlssg(true, turn.count);
                if count.is_none() {
                    streamline::dlssg(false, turn.count);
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
            Does::Alone(_) => {
                streamline::dlssg(false, turn.count.max(1));
                true
            }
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
        let Some(turn) = turn else { return 0 };
        let (now, makes) = (Instant::now(), turn.makes() && well);
        let state = if makes { streamline::dlssg_state() } else { None };
        let (status, shown) = state.map_or((u32::MAX, 1), |(status, shown, _)| (status, shown));
        // (What came before says nothing of this present.)
        let known = self.flow.on;
        let generated = self.flow.counts(makes, shown);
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
        if let Some(line) = self.flow.tally.said(now, turn.count, self.flow.status) {
            tracing::info!("{line}");
        }
        generated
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
    /// For whoever tries the window: presents with DLSS's pictures since it was last asked, what they showed, those of frames alone, and the status.
    pub(super) fn told(&mut self) -> [u32; 4] {
        let all = std::mem::take(&mut self.flow.tally);
        [all.on, all.shown, all.alone.iter().sum(), self.flow.status]
    }
}

impl Drop for Through {
    fn drop(&mut self) {
        // (The card is through with every present: [`State::settle`].)
        streamline::resizing();
        if !self.flow.asked || !streamline::active() {
            streamline::free();
        }
        streamline::window_is(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: Seen = Seen { count: 3, looked: false, menu: false, whole: true, numbered: true, regained: false };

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
        assert!(said.contains("3.98 pictures to each of 100 frames (4 are asked for)") && said.contains("alone: 2 (a menu is open), 7 (nothing to be made of);") && said.contains("anew: 1; status 0x0"), "{said}");
        assert_eq!((tally.on, tally.shown, tally.alone, tally.anew), (0, 0, [0; 7], 0));
        assert!(tally.said(start + 2 * EVERY, 1, 2).expect("ten more").contains("alone: none; turned on anew: 0; status 0x2"));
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
