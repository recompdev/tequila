//! The window with generated pictures between the engine's ([`generate`]). A part of [`super`]: it shares the window's lock.
//!
//! The pictures are made of the engine's without the interface, which is copied beside it (the engine draws into its own again before the last of
//! a frame's pictures is shown) and laid over each. The first is shown at once or a little later, the others and the engine's own, in that order, by a
//! thread of ours ([`generate::Pace`]). Now and then a present takes 20 to 40 ms, somewhere in the driver. So that thread lets go of the window's lock
//! before it presents and has only the window's turn ([`State::turn`]): what the engine shows meanwhile is made, and waits only where the window's
//! buffers are needed again. `LARP_PRESENT_UNLOCKED=0`: it keeps the lock.
//! A frame that has nothing to be made of (a menu, a film, a load), or nothing before it, is shown as if there were none of this.
//!
//! DLSS's come from NVIDIA's Streamline instead where the window's buffers are its own ([`super::through`]): nothing of this is at work then. AMD's are made
//! and shown here all the same, on the engine's queue.
//!
//! **Beside the next frame.** Neural rendering and DLSS's pictures only compute, and take longer than much of a frame. On the engine's queue the
//! engine's next frame would wait for them. So that queue only copies what they need (the picture, the interface, depth and movements) and goes on, and
//! they are made on a queue for computing, while the card draws. They get the same and do the same in the same order: the pictures are the same. Two
//! sets of [`Pictures`] take turns, so that the window still has the last while the next is made. No frame is begun before the last but one is through
//! with it: the copies of a frame wait until what the last was made of has been read. `LARP_PC_RENDER_BESIDE=0`: on the engine's queue, as in Tequila.
#[path = "lmb_cadence.rs"]
mod lmb;

use std::sync::{Condvar, Weak};
use std::time::Duration;

use super::super::dlssg::{self, Feature, Work};
use super::super::fsrfg::{self, Context};
use super::super::generate::{self, Copies, Generator, Lie, One, View};
use super::super::warp;
use super::*;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};

/// Failures one after the other until it is left alone.
const ENOUGH: u32 = 8;
/// Windows wakes a thread somewhat late: the end of a wait is not slept.
const AWAKE: Duration = Duration::from_micros(1200);

/// Whether neural rendering and DLSS's pictures are made beside the engine's next frame.
pub(super) fn beside() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PC_RENDER_BESIDE").is_ok_and(|v| v.trim() == "0"))
}

/// Whether the thread that shows pictures presents without the window's lock.
fn unlocked() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PRESENT_UNLOCKED").is_ok_and(|v| v.trim() == "0"))
}

/// Whether the last frame's own picture keeps its time when the next frame is here, where AMD's library makes them (`LARP_FRAME_GENERATION_OVERLAP=0`: it
/// is shown at once then).
fn overlaps() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_FRAME_GENERATION_OVERLAP").is_ok_and(|v| v.trim() == "0"))
}

/// A queue for that.
fn beside_queue(device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    // (Before the engine's: what the player sees next waits for it.)
    let first = !std::env::var("LARP_PC_RENDER_BESIDE").is_ok_and(|v| v.trim() == "normal");
    let priority = if first { D3D12_COMMAND_QUEUE_PRIORITY_HIGH } else { D3D12_COMMAND_QUEUE_PRIORITY_NORMAL };
    let desc = D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_COMPUTE, Priority: priority.0, ..Default::default() };
    // SAFETY: a plain creation.
    let queue = unsafe { device.CreateCommandQueue(&desc) };
    match &queue {
        Ok(_) => tracing::info!("PC renderer: neural rendering and generated pictures have a queue beside the engine's"),
        Err(e) => tracing::warn!("PC renderer: neural rendering and generated pictures have no queue of their own: {e}"),
    }
    queue.ok()
}

/// Ours for a frame, at home between lists.
struct Pictures {
    real: ID3D12Resource,
    generated: Vec<ID3D12Resource>,
    over: Option<ID3D12Resource>,
    of: ([u32; 2], DXGI_FORMAT, u32, Option<([u32; 2], DXGI_FORMAT)>),
}

/// The frame whose pictures are shown now.
struct Frame {
    pictures: Arc<Pictures>,
    /// Which of [`Generated::pictures`] they are.
    set: usize,
    canvas: Canvas,
    bright: bool,
    over_bright: bool,
    /// One of its pictures was shown.
    begun: bool,
    panes: Vec<Arc<Pane>>,
    /// What made them, for [`tickhold`].
    number: u64,
    /// Its number for Reflex, if its first picture waits: by then the engine may be at its next frame.
    marked: Option<u64>,
}

/// A frame whose pictures are shown when those of the last one are.
struct Next {
    frame: Frame,
    /// As [`Generated::behind`].
    behind: Vec<(By, u64)>,
    each: u32,
    batch: Option<lmb::Batch>,
}

/// What a maker of pictures is made for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum For {
    Dlss(dlssg::For),
    Fsr(fsrfg::For),
}

/// Who makes them, as made for the pictures of now.
#[derive(Clone)]
enum Maker {
    Dlss(Arc<Feature>),
    Fsr(Arc<Mutex<Context>>),
}

impl Maker {
    fn new(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, of: For) -> Result<Maker, String> {
        match of {
            For::Dlss(of) => Feature::new(list, of).map(|f| Maker::Dlss(Arc::new(f))),
            For::Fsr(of) => Context::new(device, of).map(|c| Maker::Fsr(Arc::new(Mutex::new(c)))),
        }
    }

    fn of(&self) -> For {
        match self {
            Maker::Dlss(feature) => For::Dlss(feature.of),
            Maker::Fsr(context) => For::Fsr(lock(context).of),
        }
    }

    /// # Safety
    /// As [`Feature::record`] and [`Context::record`]; this is kept until the list has run.
    unsafe fn record(&self, list: &ID3D12GraphicsCommandList7, work: &Work, since: Duration) -> Result<(), String> {
        // SAFETY: the caller's.
        unsafe {
            match self {
                Maker::Dlss(feature) => feature.record(list, work),
                Maker::Fsr(context) => lock(context).record(list, work, since.as_secs_f32() * 1000.0),
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Generated {
    each: u32,
    told: Option<(u32, Generator, Result<u32, String>)>,
    /// Two take turns where they are made beside the engine's next frame, or shown beside it; else there is the first alone.
    pictures: [Option<Arc<Pictures>>; 2],
    set: usize,
    /// The window's last list that reads each of them.
    read: [u64; 2],
    /// What the window's queue has to wait for before its next list. (Told to it right before that: a present may be on its way there now.)
    behind: Vec<(By, u64)>,
    /// The frame's depth and movements for what is made beside the next one, which has its own copied in the meantime.
    inputs: Option<Arc<Copies>>,
    /// Consecutive plain presents without work for the NR-only queue.
    idle: u32,
    /// The queue that gathered the last frame.
    gathered: Option<By>,
    /// The last list of a frame that was shown as it is: neural rendering may have been in it.
    pub(super) plain: u64,
    /// There is no such queue.
    no_queue: bool,
    maker: Option<Maker>,
    refused: Option<For>,
    failures: u32,
    /// The camera of the frame before, if pictures can be made between it and the next.
    earlier: Option<View>,
    pace: generate::Pace,
    // The current and spare picture sets already have separate read fences.
    // A pending pair can keep its time through the next engine submission.
    series: Option<lmb::Series>,
    batch: Option<lmb::Batch>,
    frame: Option<Frame>,
    /// The engine was at its next frame before all of the last were shown.
    next: Option<Next>,
    wake: Arc<Condvar>,
    paced: bool,
    made: u64,
    /// The picture as neural rendering made it, of a frame that came to nothing here afterwards: it is shown as it is, and that works on it once.
    pub(super) worked: Option<(ID3D12Resource, DXGI_FORMAT)>,
}

impl Generated {
    fn pending(&self) -> bool {
        self.batch.is_some() || self.pace.next().is_some()
    }

    pub(super) fn trim_idle(&mut self, short: bool) {
        if self.each != 0 || self.inputs.is_none() {
            return;
        }
        self.idle = self.idle.saturating_add(1);
        // Ignore a cut or a screenshot. The gather, compute and window lists
        // each own their resources until their own fence passes.
        if short && self.idle >= 12 {
            (self.pictures, self.inputs, self.frame) = (Default::default(), None, None);
        }
    }

    pub(super) fn on(&self) -> bool {
        self.each > 0
    }

    #[cfg(test)]
    pub(super) fn made(&self) -> u64 {
        self.made
    }
}

#[test]
fn pressure_trims_idle_neural_copies_but_never_active_generation() {
    let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
    let texture = || generate::texture(&gpu.device, &generate::plain([32, 16], DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_FLAG_NONE)).unwrap();
    let copies = Arc::new(Copies::for_tests(texture(), texture()));
    let mut generated = Generated { inputs: Some(copies.clone()), each: 1, ..Default::default() };
    for _ in 0..30 {
        generated.trim_idle(true);
    }
    generated.each = 0;
    for _ in 1..12 {
        generated.trim_idle(true);
    }
    generated.trim_idle(false);
    assert_eq!(Arc::strong_count(&copies), 2);
    generated.trim_idle(true);
    assert_eq!(Arc::strong_count(&copies), 1);
}

/// A cutscene begins (or it is switched off) while a frame's own picture and the whole next frame still wait: both are shown, in order, and nothing is
/// left that would be looked for among the pictures of a later frame, which has no generated ones.
#[test]
fn a_pause_shows_what_still_waits_and_leaves_nothing_behind() {
    let Some(gpu) = tests::presentation_test_gpu() else { return };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(tests::Never), tests::hidden, |_| Vec::new()).unwrap();
    let mut s = lock(&screen.0);
    s.apart = || false;
    let scene = 0x100usize;
    let _held = tests::texture(&gpu, &textures, scene, [64, 32], 28, |_, _| 0xff00_0000);
    assert!(s.show(&[tests::plane(&scene, 0)], None).unwrap());
    let canvas = present_canvas([64, 32], [64, 32], None, false);
    let step = Duration::from_millis(10);
    // How many of the frame's pictures were shown already, and whether the next frame waits behind it.
    for (each, gone, next) in [(2, 1, true), (3, 0, true), (3, 4, true), (1, 0, false)] {
        let frame = |s: &State, each: u32, number| {
            let texture = |flags| generate::texture(&s.device, &generate::plain([64, 32], DXGI_FORMAT_R8G8B8A8_UNORM, flags)).unwrap();
            let pictures = Arc::new(Pictures {
                real: texture(D3D12_RESOURCE_FLAG_NONE),
                generated: (0..each).map(|_| texture(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)).collect(),
                over: None,
                of: ([64, 32], DXGI_FORMAT_R8G8B8A8_UNORM, each, None),
            });
            Frame { pictures, set: 0, canvas, bright: false, over_bright: false, begun: false, panes: Vec::new(), number, marked: None }
        };
        let now = Instant::now();
        s.generated.each = each;
        s.generated.pace = Default::default();
        s.generated.pace.frame(now);
        s.generated.pace.frame(now + step * (each + 1));
        s.generated.pace.patient = true;
        s.generated.frame = Some(frame(&s, each, 1));
        s.generated.pace.later(now, each);
        for k in 0..gone {
            assert!(s.generated.pace.due(now + step * k).is_some());
        }
        s.generated.next = next.then(|| Next { frame: frame(&s, each, 2), behind: Vec::new(), each, batch: None });
        let sent = s.air.n;
        // What a cutscene comes to as well: none are made.
        assert_eq!(s.each((0, Generator::Fsr)), Ok(0));
        let g = &s.generated;
        assert!(g.next.is_none() && g.frame.is_none() && g.pace.next().is_none() && !g.pace.patient, "{each} {gone}");
        assert_eq!(s.air.n - sent, u64::from(gone <= each) + u64::from(next), "every engine's picture is shown once");
        // Neural rendering alone has a frame without generated pictures: one that is asked for all the same is left out.
        s.generated.frame = Some(frame(&s, 0, 3));
        assert!(s.draws(One::Generated(1)).unwrap().is_none());
        s.generated.frame = None;
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{}", said.join(" | "));
}

/// What the engine shows, for [`State::generates`].
pub(super) struct Engines<'a> {
    pub(super) picture: &'a Arc<Tex>,
    pub(super) bright: bool,
    pub(super) over: Option<&'a (Arc<Tex>, DXGI_FORMAT, bool)>,
    /// The interface is not in the picture.
    pub(super) apart: bool,
    pub(super) size: [u32; 2],
    /// Where it lies in the window.
    pub(super) canvas: Canvas,
    pub(super) format: DXGI_FORMAT,
    pub(super) panes: &'a [Arc<Pane>],
}

/// Shows what waits, each at its time, for as long as there is a screen.
fn paces(screen: Weak<Mutex<State>>, wake: Arc<Condvar>) {
    while let Some(screen) = screen.upgrade() {
        let mut s = lock(&screen);
        if !s.generated.pending()
            && let Some(next) = s.generated.next.take()
        {
            // (Its first picture is presented below as any other, without the window's lock.)
            s.waits_to_show(next);
        }
        let now = Instant::now();
        let custom = s.generated.batch.is_some();
        let deadline = if custom {
            // Poll the generation fence, not the fence of a Present that we
            // have not submitted yet. No sleep or spin under the screen lock.
            let ready = s.generated.behind.iter().all(|&(by, n)| s.air.done(by) >= n);
            let g = &mut s.generated;
            let clock = lock(&g.series.as_ref().expect("NGX series").clock);
            g.batch.as_mut().expect("NGX pair").next_due(&clock, now, ready)
        } else if s.generated.pace.next().is_some() {
            let done = s.air.done(s.windows());
            if s.generated.pace.begins(done, now) { s.generated.pace.next() } else { None }
        } else {
            drop(wake.wait_timeout(s, Duration::from_millis(500)));
            continue;
        };
        let sleeps = match deadline {
            None if custom => lmb::MADE_POLL,
            None => Duration::from_micros(500),
            Some(at) => match at.saturating_duration_since(now) {
                left if left > AWAKE => left - AWAKE,
                left if !left.is_zero() => {
                    drop(s);
                    while now.elapsed() < left {
                        std::thread::yield_now();
                    }
                    continue;
                }
                _ => {
                    let one = if let Some(pair) = &mut s.generated.batch {
                        if pair.real {
                            s.generated.batch = None;
                            Some(One::Real)
                        } else {
                            pair.real = true;
                            Some(One::Generated(0))
                        }
                    } else {
                        s.generated.pace.due(now)
                    };
                    if let Some(one) = one {
                        let clock = s.generated.series.as_ref().filter(|_| custom).map(|series| series.clock.clone());
                        let began = Instant::now();
                        let turn = s.turn.clone();
                        let its = lock(&turn);
                        let ready = s.draws(one);
                        if !custom && ready.is_ok() && one == One::Generated(0) {
                            let n = s.air.n;
                            s.generated.pace.sent(now, n);
                        }
                        let kept = if unlocked() {
                            drop(s);
                            // (The engine's next picture may have waited for the window as long, and not for what comes now.)
                            slow::spent(On::Screen, began.elapsed());
                            None
                        } else {
                            Some(s)
                        };
                        let shown = ready.and_then(|ready| ready.map_or(Ok(()), |picture| {
                            picture.goes()?;
                            if let Some(clock) = &clock {
                                lock(clock).shown(Some(at), Instant::now());
                            }
                            Ok::<(), String>(())
                        }));
                        drop(its);
                        if kept.is_some() {
                            slow::spent(On::Screen, began.elapsed());
                        }
                        if let Err(why) = shown {
                            let mut s = kept.unwrap_or_else(|| lock(&screen));
                            s.generated.pace.over();
                            if let Some(clock) = &clock
                                && s.generated.series.as_ref().is_some_and(|series| Arc::ptr_eq(clock, &series.clock))
                            {
                                s.generated.batch = None;
                            }
                            note(&mut s.whys, format!("a generated frame: {why}"));
                        }
                    }
                    continue;
                }
            },
        };
        drop(wake.wait_timeout(s, sleeps));
    }
}

/// Records a copy of the first picture of `from`, which is at home, into `to`.
///
/// # Safety
/// An open list; both live until it has run, and `to` is to be copied into.
unsafe fn copy(list: &ID3D12GraphicsCommandList7, from: &ID3D12Resource, to: &ID3D12Resource) {
    let whole = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
        // SAFETY: a borrowed pointer nobody releases.
        pResource: unsafe { std::mem::transmute_copy(r) },
        Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
        Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
    };
    // SAFETY: the caller's.
    unsafe { list.CopyTextureRegion(&whole(to), 0, 0, 0, &whole(from), None) };
}

/// Records copies of the first pictures of textures into others; all are at home before and after.
///
/// # Safety
/// An open list; all live until it has run.
pub(super) unsafe fn copy_all(list: &ID3D12GraphicsCommandList7, copies: &[(&ID3D12Resource, &ID3D12Resource)]) {
    let into: Vec<_> = copies.iter().map(|&(_, to)| to).collect();
    // SAFETY: the caller's.
    unsafe {
        generate::turn(list, &into, Lie::Home, Lie::CopiedInto);
        copies.iter().for_each(|(from, to)| copy(list, from, to));
        generate::turn(list, &into, Lie::CopiedInto, Lie::Home);
    }
}

/// A picture that lies in the window's buffer and is presented next.
struct Ready {
    out: Out,
    one: One,
    /// There is nothing between this and the engine's last.
    alone: bool,
    /// Its number for Reflex and [`tickhold`].
    marked: u64,
}

impl Ready {
    /// The present itself. The window's turn is the caller's; its lock need not be.
    fn goes(self) -> Result<(), String> {
        let began = Instant::now();
        let done = self.out.present(!self.alone, self.one != One::Real);
        let took = began.elapsed().as_micros() as u64;
        tickhold::blocked(self.marked, took);
        reflex::present_end(self.marked, took);
        done?;
        frames::given(self.one != One::Real);
        Ok(())
    }
}

impl State {
    /// How many are made to each frame from here on; what changes is said, and what is not needed any more goes. Where none are made any more (off, or a
    /// cutscene plays) what still waits is shown first: its pictures go.
    fn each(&mut self, (count, who): (u32, Generator)) -> Result<u32, String> {
        generate::sweep();
        let wanted = generate::wanted_by((count, who));
        // (Intel's come from the window's own buffers, and DLSS's where those are Streamline's: nothing of this is at work.)
        let elsewhere = who == Generator::Xess || who == Generator::Dlss && self.chain.as_ref().is_some_and(|c| c.streamline.is_some());
        let each = if elsewhere { 0 } else { wanted.clone().unwrap_or(0) };
        let shown = if each == 0 && self.generated.each != 0 { self.empties() } else { Ok(()) };
        let g = &mut self.generated;
        let now = (count, who, wanted);
        if g.told.as_ref() != Some(&now) {
            match &now.2 {
                Ok(0) if g.told.is_some() => tracing::info!("frame generation: off"),
                Ok(0) => {}
                Ok(n) => {
                    // (No screen shows more than that, whatever is generated.)
                    let screen = self.chain.as_ref().and_then(|c| refresh::mode_of(c.window)).map_or(String::new(), |(_, hertz)| format!("; the screen shows {hertz} pictures a second"));
                    tracing::info!("frame generation: on, {}x by {} ({}x was asked for){screen}", n + 1, who.name(), count + 1);
                }
                Err(why) => tracing::warn!("frame generation: off, {}x was asked for: {why}", count + 1),
            }
            g.told = Some(now);
        }
        if each != g.each {
            g.each = each;
            g.earlier = None;
            if each == 0 {
                // (Lists that still use them have them.)
                (g.pictures, g.inputs, g.maker, g.frame, g.refused) = (Default::default(), None, None, None, None);
                generate::let_go();
            }
        }
        shown.map(|()| each)
    }

    /// Every engine's picture that still waits is shown, in order, and nothing waits afterwards, whatever became of them.
    fn empties(&mut self) -> Result<(), String> {
        let shown = self.catch_up();
        self.generated.pace.over();
        self.generated.next = None;
        shown
    }

    /// The thread that shows them, once there are any.
    pub(super) fn has_pacer(&mut self, of: &Arc<Mutex<State>>) {
        if self.generated.each == 0 || self.generated.paced {
            return;
        }
        self.generated.paced = true;
        let (screen, wake) = (Arc::downgrade(of), self.generated.wake.clone());
        if let Err(e) = std::thread::Builder::new().name("pc-generated".into()).spawn(move || {
            // SAFETY: this thread's own priority.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
            paces(screen, wake);
        }) {
            generate::give_up(generate::asked().1, format!("no thread shows them: {e}"));
        }
    }

    /// The engine's next frame is here: its last one is shown now if it was not yet, and what was generated is left out.
    pub(super) fn catch_up(&mut self) -> Result<(), String> {
        self.generated.pace.patient = false;
        self.flush_pair()?;
        self.generated.series = None;
        if let Some(next) = self.generated.next.take() {
            self.generated.frame = Some(next.frame);
            self.generated.behind.extend(next.behind);
            self.put(One::Real)?;
        }
        Ok(())
    }

    /// Only a slot reuse, cut, shutdown or mode change may force a real picture.
    /// Hold the presentation turn while reading the preceding Present timestamp.
    fn flush_pair(&mut self) -> Result<(), String> {
        if self.generated.batch.take().is_some() {
            let clock = self.generated.series.as_ref().expect("NGX series").clock.clone();
            let turn = self.turn.clone();
            let _its = lock(&turn);
            let at = lock(&clock).forced(Instant::now());
            while Instant::now() < at { std::thread::yield_now(); }
            if let Some(real) = self.draws(One::Real)? {
                real.goes()?;
                lock(&clock).shown(None, Instant::now());
            }
        } else if self.generated.pace.over() {
            self.put(One::Real)?;
        }
        Ok(())
    }

    /// The engine's next frame is here, and it may be shown after what still waits of the last one. Where the card is the limit, it has made a frame's
    /// first picture only shortly before the engine is at its next frame: the engine's own, shown at once then, came right behind that picture, and the
    /// next one long after.
    pub(super) fn goes_on_showing(&mut self) -> Result<(), String> {
        self.generated.pace.patient = true;
        // (Two frames behind: this one is not to wait for both.)
        let Some(next) = self.generated.next.take() else { return Ok(()) };
        self.flush_pair()?;
        self.begins_to_show(next)
    }

    /// Whether that is so for `request`: the pictures lie in a set of their own then, and the window has its own queue, which waits for no later frame.
    pub(super) fn overlaps(&self, request: (u32, Generator)) -> bool {
        let g = &self.generated;
        if g.series.is_some() {
            return request == (1, Generator::Dlss) && g.each == 1 && self.makes_beside(request);
        }
        overlaps() && request.1 == Generator::Fsr && request.0 > 0 && g.on() && self.presents.is_some()
    }

    /// The first of its pictures is shown, now or a little later, and the others wait.
    fn begins_to_show(&mut self, next: Next) -> Result<(), String> {
        let now = Instant::now();
        let each = next.each;
        if next.batch.is_some() || !self.generated.pace.waits(now, each).is_zero() {
            self.waits_to_show(next);
            return Ok(());
        }
        self.generated.frame = Some(next.frame);
        self.generated.behind.extend(next.behind);
        self.put(One::Generated(0))?;
        self.generated.pace.plan(now, each, self.air.n);
        Ok(())
    }

    /// All of its pictures wait for the thread that shows them, the first for no time at all if it is due.
    fn waits_to_show(&mut self, next: Next) {
        let Next { mut frame, behind, each, batch } = next;
        let now = Instant::now();
        frame.marked = frame.marked.or_else(|| Some(reflex::submitted()));
        self.generated.frame = Some(frame);
        self.generated.behind.extend(behind);
        if batch.is_some() {
            self.generated.batch = batch;
            return;
        }
        let waits = self.generated.pace.waits(now, each);
        self.generated.pace.later(now + waits, each);
    }

    /// Whether what is made of the engine's frames for `request` is made beside the next one, as far as is known.
    pub(super) fn makes_beside(&self, request: (u32, Generator)) -> bool {
        let who = (request.0 > 0).then_some(request.1);
        beside() && self.presents.is_some() && who != Some(Generator::Fsr) && !self.generated.no_queue
    }

    /// Whether what `who` makes, and neural rendering, go to a queue of their own, which there is then.
    fn has_beside(&mut self, who: Option<Generator>) -> bool {
        // (AMD's library has its own way with queues.)
        if !beside() || self.presents.is_none() || who == Some(Generator::Fsr) || self.generated.no_queue {
            return false;
        }
        if self.beside.is_none() {
            self.beside = beside_queue(&self.device);
            self.generated.no_queue = self.beside.is_none();
        }
        self.beside.is_some()
    }

    /// Makes the pictures between the last frame and this one, and begins to show them. `false`: the frame is shown as it is. `plain`: it has to be.
    /// `ended`: whose queue for the end of a frame has this one's, beside the next: it is taken if that is over here.
    pub(super) fn generates(&mut self, of: &Engines, plain: bool, request: (u32, Generator), ended: &mut Option<&Submission>) -> Result<bool, String> {
        let each = self.each(request)?;
        if each == 0 {
            return self.works_beside(of, plain, ended);
        }
        let now = Instant::now();
        let who = request.1;
        let (since, stalled) = self.generated.pace.frame(now);
        // (Whatever ends this early leaves the next frame without one before it.)
        let earlier = self.generated.earlier.take();
        let Some((mut inputs, view)) = generate::take().filter(|i| !plain && i.moves).and_then(|i| i.view.map(|view| (i, view))) else { return Ok(false) };
        let bright = of.format == DXGI_FORMAT_R16G16B16A16_FLOAT || of.bright;
        let made_for = match who {
            Generator::Fsr => For::Fsr(fsrfg::For::of(of.size, of.format, &inputs.said, bright)),
            _ => For::Dlss(dlssg::For { size: of.size, format: of.format, render: inputs.said.render }),
        };
        if self.generated.refused == Some(made_for) {
            return Ok(false);
        }
        let beside = self.has_beside(Some(who));
        let overlaps = self.generated.pace.patient;
        let pictures = match self.pictures(of, each, beside || overlaps) {
            Ok(pictures) => pictures,
            Err(why) => {
                generate::give_up(who, why);
                return Ok(false);
            }
        };
        let reset = inputs.said.reset || earlier.is_none() || stalled;
        // (What is shown of the last frame from here on does not wait for this one.)
        let last = std::mem::take(&mut self.generated.behind);
        let mut number = 0;
        if beside {
            let copies = self.kept(&inputs.copies)?;
            number = self.gathers(of, &pictures, Some((&inputs.copies, &copies)), now, ended.take())?;
            inputs.copies = copies;
        } else {
            ended.take().inspect(|l| l.goes_on());
        }
        let (n, list) = self.opens(beside)?;
        let mut keeps = warp::Keeps::new();
        // SAFETY: an open list of ours; the engine's pictures are at home, as are ours, and all are kept with it.
        let worked = unsafe { self.neural(&list, of, &pictures, beside.then_some(&inputs.copies), &mut keeps) };
        let turned = warp::Picture { texture: &pictures.real, size: of.size, format: of.format };
        let field = self.warp.before_generated(&self.device, &list, turned, &inputs, &view, reset, of.apart, &mut keeps);
        let maker = match self.generated.maker.clone().filter(|m| m.of() == made_for) {
            Some(maker) => Ok(maker),
            None => Maker::new(&self.device, &list, made_for),
        };
        let done = maker.as_ref().map_err(String::clone).and_then(|maker| {
            let field = field.as_ref().map(|f| &f.texture);
            let reads: Vec<_> = [&pictures.real, &inputs.copies.depth, &inputs.copies.vectors].into_iter().chain(field).collect();
            let writes: Vec<_> = pictures.generated.iter().collect();
            let earlier = earlier.as_ref().unwrap_or(&view);
            let work = Work { picture: &pictures.real, into: &pictures.generated, inputs: &inputs, view: &view, earlier, reset, bright, field };
            // (AMD's library turns them itself.)
            // SAFETY: an open list of ours; all of them are kept with it.
            let ours = |textures, from, to| if matches!(maker, Maker::Dlss(_)) { unsafe { generate::turn(&list, textures, from, to) } };
            ours(&reads, Lie::Home, Lie::Read);
            ours(&writes, Lie::Home, Lie::Written);
            // SAFETY: as above; the maker is kept with the list too.
            let done = unsafe { maker.record(&list, &work, since) };
            ours(&writes, Lie::Written, Lie::Home);
            ours(&reads, Lie::Read, Lie::Home);
            done
        });
        keeps.push(Box::new((pictures.clone(), inputs.copies.clone(), maker.clone().ok())));
        if beside {
            self.goes_beside(n, keeps)?;
        } else {
            let flight = &mut self.air.all[n];
            flight.pictures.extend(std::iter::once(of.picture).chain(of.over.map(|o| &o.0)).cloned());
            flight.keeps.append(&mut keeps);
            // (What the window still reads of the last frame's pictures comes first, and what was made of them beside this.)
            if self.presents.is_some() {
                self.air.behind(&self.queue, By::Window, self.generated.read[self.generated.set])?;
                self.air.behind(&self.queue, By::Window, self.generated.plain)?;
            }
            self.air.after(&self.queue, By::Beside)?;
            self.air.fly(n, &self.queue, By::Engine)?;
            if self.presents.is_some() {
                let n = self.air.signal(&self.queue, By::Engine)?;
                self.generated.behind.push((By::Engine, n));
            }
            number = tickhold::sent(&self.queue, now);
        }
        let set = self.generated.set;
        let g = &mut self.generated;
        super::super::antilag::rendered();
        g.worked = worked.filter(|_| !beside);
        match maker {
            Ok(maker) => g.maker = Some(maker),
            Err(_) => g.refused = Some(made_for),
        }
        let behind = std::mem::replace(&mut g.behind, last);
        let frame = Frame { pictures, set, canvas: of.canvas, bright: of.bright, over_bright: of.over.is_some_and(|o| o.2), begun: false, panes: of.panes.to_vec(), number, marked: None };
        let mut next = Next { frame, behind, each, batch: None };
        if let Err(why) = done {
            if field.is_some() {
                // (It may be what DLSS does not take: the next goes without.)
                self.warp.refuses(of.size);
            }
            if !generate::fewer(who, each, &why) {
                g.failures += 1;
            }
            if g.failures == ENOUGH {
                let helps = if who == Generator::Dlss { " (a newer nvngx_dlssg.dll in the folder dlss beside the program may help)" } else { "" };
                generate::give_up(who, format!("{ENOUGH} failures one after the other, the last: {why}{helps}"));
            }
            note(&mut self.whys, format!("a generated frame: {why}"));
            self.generated.next = Some(next);
            return self.catch_up().map(|()| true);
        }
        g.failures = 0;
        g.earlier = Some(view);
        if reset {
            // (Between this and what was before there is nothing to be made: the engine's own is shown.)
            self.generated.next = Some(next);
            return self.catch_up().map(|()| true);
        }
        if g.made == 0 {
            tracing::info!("frame generation: the first pictures are made: {}x, {made_for:?}, interface {}", each + 1, if of.over.is_some() { "beside it" } else { "none or in the picture" });
        }
        g.made += u64::from(each);
        if beside && (each, who) == (1, Generator::Dlss) && lmb::enabled() {
            static LOG: std::sync::Once = std::sync::Once::new();
            LOG.call_once(|| tracing::info!("LMB pacing active: native NGX 2x, two slots, 75% minimum step, GPU-ready clock"));
            next.batch = Some(self.generated.series.get_or_insert_with(lmb::Series::default).submit(now));
        }
        if self.generated.pending() {
            next.frame.marked = Some(reflex::submitted());
            self.generated.next = Some(next);
        } else {
            self.begins_to_show(next)?;
        }
        self.generated.wake.notify_one();
        Ok(true)
    }

    /// Without generated pictures: neural rendering alone is done beside the engine's next frame. `false`: it is done where the frame is shown.
    fn works_beside(&mut self, of: &Engines, plain: bool, ended: &mut Option<&Submission>) -> Result<bool, String> {
        // (Frame Warp has to turn the picture it makes, right before that is shown. Streamline's buffers belong to the engine's queue: no other goes on beside
        // it, and what Streamline is told is recorded with the picture as it is shown.)
        if plain || warp::wanted() || self.chain.as_ref().is_none_or(|c| c.intel.is_some() || c.streamline.is_some()) {
            return Ok(false);
        }
        let Some(frames) = super::super::neural::next() else { return Ok(false) };
        if !self.has_beside(None) {
            return Ok(false);
        }
        let now = Instant::now();
        let pictures = self.pictures(of, 0, true)?;
        let copies = self.kept(&frames)?;
        let number = self.gathers(of, &pictures, Some((&frames, &copies)), now, ended.take())?;
        let (n, list) = self.opens(true)?;
        let mut keeps = warp::Keeps::new();
        // SAFETY: an open list of ours; our pictures are at home, and all are kept with it.
        unsafe { self.neural(&list, of, &pictures, Some(&copies), &mut keeps) };
        keeps.push(Box::new((pictures.clone(), copies)));
        self.goes_beside(n, keeps)?;
        let set = self.generated.set;
        super::super::antilag::rendered();
        self.generated.frame = Some(Frame { pictures, set, canvas: of.canvas, bright: of.bright, over_bright: of.over.is_some_and(|o| o.2), begun: false, panes: of.panes.to_vec(), number, marked: None });
        self.put(One::Real).map(|()| true)
    }

    /// An open list, and its place: one that only computes, if `beside`.
    fn opens(&mut self, beside: bool) -> Result<(usize, ID3D12GraphicsCommandList7), String> {
        let n = self.air.opened(&self.device, beside)?;
        Ok((n, if beside { &self.air.beside } else { &self.air.all }[n].list.clone()))
    }

    /// Where the frame's depth and movements lie for what is made beside the next one.
    fn kept(&mut self, like: &Arc<Copies>) -> Result<Arc<Copies>, String> {
        if let Some(copies) = self.generated.inputs.as_ref().filter(|c| c.of == like.of) {
            return Ok(copies.clone());
        }
        let copies = Arc::new(Copies::like(&self.device, &like.depth, &like.vectors)?);
        // (Lists that still use the last have it.)
        self.generated.inputs = Some(copies.clone());
        Ok(copies)
    }

    /// The engine's queue copies the frame into ours and is through with it, or that for the end of a frame, if it has `ended` there. Its number for
    /// [`tickhold`].
    fn gathers(
        &mut self,
        of: &Engines,
        into: &Arc<Pictures>,
        inputs: Option<(&Arc<Copies>, &Arc<Copies>)>,
        now: Instant,
        ended: Option<&Submission>,
    ) -> Result<u64, String> {
        let (queue, by) = match (&self.ends, ended) {
            (Some(ends), Some(_)) => (ends.clone(), By::End),
            _ => {
                ended.inspect(|l| l.goes_on());
                (self.queue.clone(), By::Engine)
            }
        };
        let (n, list) = self.opens(false)?;
        let copies: Vec<_> = std::iter::once((&of.picture.resource, &into.real)).chain(of.over.map(|o| &o.0.resource).zip(into.over.as_ref())).collect();
        // SAFETY: an open list of ours; the engine's pictures are at home, as are ours, and all are kept with it.
        unsafe {
            copy_all(&list, &copies);
            if let Some((from, to)) = inputs {
                from.copy_to(&list, to);
            }
        }
        let flight = &mut self.air.all[n];
        flight.pictures.extend(std::iter::once(of.picture).chain(of.over.map(|o| &o.0)).cloned());
        flight.keeps.push(Box::new((into.clone(), inputs.map(|(a, b)| (a.clone(), b.clone())))));
        let reads: Vec<u32> = flight.pictures.iter().map(|t| t.id).collect();
        // (What the last frame was made of was read, and the window has shown what lay in these.)
        self.air.after(&queue, By::Beside)?;
        self.air.behind(&queue, By::Window, self.generated.read[self.generated.set])?;
        self.air.fly(n, &queue, by)?;
        self.generated.gathered = Some(by);
        Ok(match ended.filter(|_| by == By::End) {
            Some(lists) => {
                lists.is_over(&reads);
                // (The engine's queue was through with this frame where the end of it began.)
                tickhold::last()
            }
            None => tickhold::sent(&queue, now),
        })
    }

    /// The list at `n` goes behind what was gathered, and the window's next one behind it.
    fn goes_beside(&mut self, n: usize, mut keeps: warp::Keeps) -> Result<(), String> {
        let (Some(queue), true) = (&self.beside, self.presents.is_some()) else { return Err("no queue beside the engine's".into()) };
        self.air.beside[n].keeps.append(&mut keeps);
        self.air.after(queue, self.generated.gathered.unwrap_or(By::Engine))?;
        self.air.behind(queue, By::Window, self.generated.plain)?;
        self.air.fly(n, queue, By::Beside)?;
        self.generated.behind.push((By::Beside, self.air.last[By::Beside as usize]));
        Ok(())
    }

    /// The window's queue goes on when what it shows next is made. The window's turn is the caller's.
    pub(super) fn waits_for_what_it_shows(&mut self) -> Result<(), String> {
        for (by, n) in std::mem::take(&mut self.generated.behind) {
            if let Some(presents) = &self.presents {
                self.air.behind(presents, by, n)?;
            }
        }
        Ok(())
    }

    /// Neural rendering works on the frame's picture, and the frame lies in ours. What it made, if it did. `beside`: the picture lies in ours already, and
    /// its depth and movements there.
    ///
    /// # Safety
    /// `list` is open; the engine's pictures and `pictures` are at home and live until it has run.
    unsafe fn neural(
        &self,
        list: &ID3D12GraphicsCommandList7,
        of: &Engines,
        pictures: &Pictures,
        beside: Option<&Arc<Copies>>,
        keeps: &mut warp::Keeps,
    ) -> Option<(ID3D12Resource, DXGI_FORMAT)> {
        let white = of.bright.then(hdr::first_white);
        let picture = if beside.is_some() { &pictures.real } else { &of.picture.resource };
        // SAFETY: the caller's.
        unsafe {
            let opened = beside.is_none() && super::super::neural::asked();
            if opened {
                super::super::layouts::lay_open(list, of.picture, true);
            }
            let worked = super::super::neural::over(&self.device, list, picture, white, beside, keeps);
            if opened {
                super::super::layouts::lay_open(list, of.picture, false);
            }
            // (Neural rendering's has the format of the engine's, or a kin the card copies.)
            let made = worked.as_ref().map(|w| (&w.0, &pictures.real));
            let copies: Vec<_> = if beside.is_some() {
                made.into_iter().collect()
            } else {
                std::iter::once(made.unwrap_or((picture, &pictures.real))).chain(of.over.map(|o| &o.0.resource).zip(pictures.over.as_ref())).collect()
            };
            copy_all(list, &copies);
            worked
        }
    }

    /// Ours for the next frame: the other set, if they are made `beside` the engine's.
    fn pictures(&mut self, of: &Engines, each: u32, beside: bool) -> Result<Arc<Pictures>, String> {
        let over = of.over.map(|(t, format, _)| ([t.title.width as u32, t.title.height], *format));
        let key = (of.size, of.format, each, over);
        let g = &mut self.generated;
        g.idle = 0;
        g.set = if beside { 1 - g.set } else { 0 };
        if !beside {
            g.pictures[1] = None;
        }
        if let Some(pictures) = g.pictures[g.set].as_ref().filter(|p| p.of == key) {
            return Ok(pictures.clone());
        }
        let texture = |size, format, flags| generate::texture(&self.device, &generate::plain(size, format, flags));
        let made = Arc::new(Pictures {
            real: texture(of.size, of.format, D3D12_RESOURCE_FLAG_NONE)?,
            generated: (0..each).map(|_| texture(of.size, of.format, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)).collect::<Result<_, _>>()?,
            over: over.map(|(size, format)| texture(size, format, D3D12_RESOURCE_FLAG_NONE)).transpose()?,
            of: key,
        });
        self.generated.pictures[self.generated.set] = Some(made.clone());
        Ok(made)
    }

    /// One of the frame's pictures goes into the window, with what lies over it.
    fn put(&mut self, one: One) -> Result<(), String> {
        let turn = self.turn.clone();
        let _its = lock(&turn);
        self.draws(one)?.map_or(Ok(()), Ready::goes)
    }

    /// The same up to the present. The window's turn is the caller's.
    fn draws(&mut self, one: One) -> Result<Option<Ready>, String> {
        self.recover_present()?;
        self.waits_for_what_it_shows()?;
        let Some(frame) = &self.generated.frame else { return Ok(None) };
        let chain = self.chain.as_ref().ok_or("there is no window")?;
        let pictures = &frame.pictures;
        let texture = match one {
            // (One that is not this frame's has nothing to show.)
            One::Generated(i) => match pictures.generated.get(i) {
                Some(texture) => texture,
                None => return Ok(None),
            },
            One::Real => &pictures.real,
        };
        let (whose, set) = (self.windows(), frame.set);
        let n = self.air.open(&self.device)?;
        let list = self.air.all[n].list.clone();
        // SAFETY: a plain query.
        let (buffer, view) = &chain.targets[unsafe { chain.swap.GetCurrentBackBufferIndex() } as usize];
        let over = pictures.over.as_ref().zip(pictures.of.3).map(|(t, (_, format))| Part { texture: t, format, bright: frame.over_bright });
        let laid = Laid { under: Part { texture, format: pictures.of.1, bright: frame.bright }, over, white: chain.white(), shines: hdr::laid_as_light(chain.bright) };
        // SAFETY: an open list of ours; the buffer, our pictures (kept with the list) and the panels' sheets live until it has run.
        unsafe {
            barrier(&list, buffer, Use::Shown, Use::Target);
            self.pass.draw(&self.device, &list, n as u32, *view, frame.canvas, pictures.of.0, chain.format, &laid)?;
            for pane in &frame.panes {
                let sheet = Sheet::of(&mut self.sheets, &self.device, pane, self.air.done(whose));
                if let Err(why) = sheet.and_then(|at| self.pass.lay(&self.device, &list, chain.format, pane, at, chain.white())) {
                    note(&mut self.whys, format!("a panel: {why}"));
                }
            }
            barrier(&list, buffer, Use::Target, Use::Shown);
        }
        self.air.all[n].keeps.push(Box::new(pictures.clone()));
        self.air.fly(n, self.presents.as_ref().unwrap_or(&self.queue), whose)?;
        self.generated.read[set] = self.air.last[whose as usize];
        self.sheets.sent(self.air.n);
        // (Reflex counts the engine's frames: the first picture shown of each is its present.)
        let first = !frame.begun;
        // (The second goes out at a time of its own, whatever the card is at: it says nothing of what the next frame needs.)
        let marked = match frame.marked.filter(|_| first) {
            Some(marked) => {
                reflex::present_start(marked);
                marked
            }
            None if first => reflex::present_begin(),
            None => 0,
        };
        tickhold::presented(marked, frame.number);
        // (The engine's own alone goes out as any frame without all this.)
        let alone = pictures.generated.is_empty();
        tickhold::synced_to(if alone { refresh::waited(chain.window) } else { None });
        let out = chain.out();
        // (Said now: when the present is over, the frame here may be the next.)
        if let Some(frame) = &mut self.generated.frame {
            frame.begun = true;
        }
        if one == One::Real {
            self.generated.pace.ends(Instant::now());
        }
        Ok(Some(Ready { out, one, alone, marked }))
    }
}

/// A pending NGX pair must survive one more submission. Draining it for a
/// mode switch must present each outstanding real frame exactly once.
#[test]
fn lmb_two_slots_pause_and_reuse() {
    let Some(gpu) = tests::presentation_test_gpu() else {
        eprintln!("skipped: no WARP adapter");
        return;
    };
    let textures = Arc::new(Textures::new(&gpu.device).unwrap());
    let screen = Screen::new(&gpu.device, gpu.queue.clone(), textures.clone(), Box::new(tests::Never), tests::hidden, |_| Vec::new()).unwrap();
    let mut s = lock(&screen.0);
    s.apart = || false;
    let scene = 0x100usize;
    let _held = tests::texture(&gpu, &textures, scene, [64, 32], 28, |_, _| 0xff00_0000);
    assert!(s.show(&[tests::plane(&scene, 0)], None).unwrap());
    let canvas = present_canvas([64, 32], [64, 32], None, false);
    let make = |s: &State, set: usize| {
        let texture = |flags| generate::texture(&s.device, &generate::plain([64, 32], DXGI_FORMAT_R8G8B8A8_UNORM, flags)).unwrap();
        let pictures = Arc::new(Pictures {
            real: texture(D3D12_RESOURCE_FLAG_NONE),
            generated: vec![texture(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)],
            over: None, of: ([64, 32], DXGI_FORMAT_R8G8B8A8_UNORM, 1, None),
        });
        Frame { pictures, set, canvas, bright: false, over_bright: false, begun: false, panes: Vec::new(), number: 1, marked: None }
    };
    for generated_sent in [false, true] {
        let mut series = lmb::Series::default();
        let t = Instant::now();
        let mut pair = series.submit(t);
        pair.real = generated_sent;
        s.generated.each = 1;
        s.generated.batch = Some(pair);
        s.generated.frame = Some(make(&s, 0));
        s.generated.series = Some(series);
        let sent = s.air.n;
        s.goes_on_showing().unwrap();
        assert_eq!(s.air.n, sent, "next submission must not flush the prior real frame");
        let batch = s.generated.series.as_mut().unwrap().submit(t + Duration::from_millis(32));
        s.generated.next = Some(Next { frame: make(&s, 1), behind: Vec::new(), each: 1, batch: Some(batch) });
        s.goes_on_showing().unwrap();
        assert_eq!(s.air.n, sent + 1, "reusing the oldest slot forces just its real frame");
        assert_eq!(s.generated.frame.as_ref().unwrap().set, 1);
        assert!(s.generated.pending() && s.generated.next.is_none());
        assert_eq!(s.each((0, Generator::Dlss)).unwrap(), 0);
        assert_eq!(s.air.n, sent + 2);
        assert!(s.generated.series.is_none() && !s.generated.pending());
        assert!(s.generated.frame.is_none() && s.generated.next.is_none());
    }

    // Drive the real presentation thread with two queued pairs. A synthetic
    // compute fence deliberately completes after the second pair arrives.
    let mut series = lmb::Series::default();
    let t = Instant::now();
    let sent = s.air.n;
    let fence = s.air.fences[By::Beside as usize].clone();
    let value = s.air.done(By::Beside) + 1;
    s.generated.each = 1;
    s.generated.batch = Some(series.submit(t));
    s.generated.behind.push((By::Beside, value));
    s.generated.frame = Some(make(&s, 0));
    let queued = series.submit(t + Duration::from_micros(33_333));
    s.generated.next = Some(Next { frame: make(&s, 1), behind: Vec::new(), each: 1, batch: Some(queued) });
    s.generated.series = Some(series);
    s.has_pacer(&screen.0);
    drop(s);
    std::thread::sleep(Duration::from_millis(20));
    // SAFETY: an otherwise unused fence owned by this synthetic test.
    unsafe { fence.Signal(value).unwrap() };
    let released = Instant::now();
    let mut s = loop {
        let s = lock(&screen.0);
        if !s.generated.pending() && s.generated.next.is_none() { break s; }
        assert!(released.elapsed() < Duration::from_secs(5), "presentation queue stalled");
        drop(s);
        std::thread::sleep(Duration::from_millis(1));
    };
    { let _present_finished = lock(&s.turn); }
    assert_eq!(s.air.n - sent, 4, "both pairs must be presented");
    assert!(released.elapsed() >= Duration::from_millis(36), "pairs bunched up");
    println!("WARP presentation thread released two NGX-shaped pairs in {:?}", released.elapsed());
    s.each((0, Generator::Dlss)).unwrap();
    assert!(gpu.complaints().is_empty());
}
