//! VIPT: path traced light in the place of the engine's probes, reflections, lamps and shadow masks. Experimental, and off until the player asks.
//!
//! It is a hybrid. The engine draws its surfaces and shades the picture at the end as ever; what light falls on each pixel, and what each mirrors,
//! comes from paths through the structures the engine has built for its own rays, with its materials, textures, lamps, sun and sky. NVIDIA's Ray
//! Reconstruction makes a picture of that, so without DLSS and it nothing here runs.
//!
//! * [`places`]: where the arguments of the engine's programs have what ours read. [`programs`]: ours, as `build_vipt.rs` made them.
//! * [`settings`]: the profiles, and the words programs get. [`world`]: the memory of the paths, and how large a picture may be.
//! * [`tracer`]: the pipelines, and what runs after what. `vipt/record.rs`, a part of the recorder: before and behind which of the engine's dispatches.
//! * [`guides`]: what Ray Reconstruction is told of this light.
//!
//! **While it is off** a word is read for each dispatch and draw, and no memory, pipeline or list is ours. **While something is missing** the engine's
//! own light stays, whole, and F1 and the log say what is missing: [`Here::turn`] looks each frame at what lasts, [`Here::begins`] and [`Here::scenes`]
//! at the frame itself. The engine's probes and mirror tiles are culled on the GPU only while our light replaces them ([`Here::runs`]).
//!
//! After VIPT 0.4.2 by noasden (`ATTRIBUTION.md`), whose shaders these are; there it is a mod that listens to Direct3D from outside.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, RwLock, RwLockReadGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12GraphicsCommandList7};

use super::rays::Rays;
use super::recorder::Renderer;
use super::{card, rr};

pub(in crate::render) mod tracer;
pub(in crate::render) mod guides;
mod looks;
pub(in crate::render) mod places;
mod programs;
pub(in crate::render) mod settings;
mod world;

pub(in crate::render) use tracer::Tracer;
pub(crate) use guides::ask_fused_guides;
pub(crate) use settings::{
    ask, ask_bounces, ask_cells, ask_half_paths, ask_profile, ask_split, ask_vanilla_sun, off_for_now, on, owe, seen, split,
};
use settings::{PROFILES, Profile};

/// So many frames may lie between what one list of the engine's says and another uses: those of two frames are recorded side by side.
const BESIDE: u64 = 3;
/// For so many frames Ray Reconstruction may have made no picture before ours is no picture any more.
const UNSEEN: u64 = 8;
/// So many gathers have to say the same size before lists beside theirs go by it.
const STANDS: u32 = 16;
/// Memory that nobody can use for so long goes back.
const IDLE: Duration = Duration::from_secs(10);
/// So long it stays after the key turned it off: to have it back at once is what the key is for. (Off in the menu, it goes at once.)
const COMPARES: Duration = Duration::from_secs(60);

/// What the player is told is seen.
pub(crate) const WHOLE: &str = "VIPT on";
pub(crate) const BOTH: &str = "Left: the game's light. Right: VIPT";

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(|e| e.into_inner())
}

/// What nobody gets any more, until the card is through with it.
///
/// Who recorded with it had his own hold on it ([`Arc`]), and may have begun his list only after it was taken away: on another thread than the one a frame
/// ends on, or as NVIDIA's call for a picture, whose list comes behind the one its guides were made in. Lists count from when nobody has such a hold any
/// more, not from when it was taken away.
struct Leaves<T> {
    what: T,
    alone: Option<Instant>,
}

impl<T> Leaves<T> {
    fn new(what: T) -> Leaves<T> {
        Leaves { what, alone: None }
    }

    /// Whether it may go. `held`: somebody may still record with it. `through`: the card is through with all lists begun before then.
    fn may_go(&mut self, held: impl FnOnce(&mut T) -> bool, now: Instant, through: impl FnOnce(Instant) -> bool) -> bool {
        if held(&mut self.what) {
            self.alone = None;
            return false;
        }
        through(*self.alone.get_or_insert(now))
    }
}

/// Somebody else has a hold on it. (Of something nobody can get any more: what is found alone stays so.)
fn is_shared<T: ?Sized>(what: &mut Arc<T>) -> bool {
    Arc::get_mut(what).is_none()
}

/// The scenes the rays of a frame go through: the card's addresses of the structures, and of where the triangles of their instances are.
pub(super) struct Scenes {
    pub(super) at: [u64; 2],
    pub(super) instances: [u64; 2],
    /// The second is one of its own. (Else it is the first again.)
    pub(super) second: bool,
}

/// What a frame of ours begins with.
pub(super) struct Begins {
    pub(super) groups: [u32; 2],
    pub(super) profile: &'static Profile,
    /// Nothing that is kept of earlier frames counts.
    pub(super) anew: bool,
}

/// What it did since the start.
pub(super) struct Counts {
    /// Frames whose light was ours, and gathers of the engine's that had none of ours.
    ours: AtomicU64,
    theirs: AtomicU64,
    /// How often what is kept was let go.
    anew: AtomicU64,
    pub(super) glass: AtomicU64,
    pub(super) water: AtomicU64,
    pub(super) sun: AtomicU64,
    pub(super) lamps: AtomicU64,
    /// Pictures Ray Reconstruction was told of our light for.
    pub(super) guides: AtomicU64,
    /// Mirrors, probes, water, glass and lamps, in that order. Count actual omissions only.
    pub(super) pruned: [AtomicU64; 5],
    pub(super) mirror_seen: AtomicU64,
    pub(super) tiles_zeroed: AtomicU64,
    pub(super) probes_marked: AtomicU64,
    /// Where `Steps::paths` ran: engine async compute queue, dedicated BESIDE compute queue, or inline graphics queue.
    pub(super) paths_compute: AtomicU64,
    pub(super) paths_beside: AtomicU64,
    pub(super) paths_graphics: AtomicU64,
}

impl Counts {
    pub(super) fn count(&self, what: &AtomicU64) {
        what.fetch_add(1, Relaxed);
    }
}

struct Making {
    level: usize,
    /// Set: nobody wants it any more.
    given_up: Arc<AtomicBool>,
    thread: JoinHandle<Result<Tracer, String>>,
}

/// The tracer, and what comes and goes with it. Only a frame's end changes it.
struct House {
    making: Option<Making>,
    /// What lists on their way to the card may still use, and since when nobody else does.
    old: Vec<(Instant, Box<Tracer>)>,
    /// It could not be made for this level.
    refused: Option<(usize, String)>,
    /// Since when it is there for nothing.
    idle: Option<Instant>,
}

#[derive(Clone, Copy)]
struct Named {
    frame: u64,
    at: [u64; 2],
}

/// What a frame was last like.
#[derive(Clone, Copy)]
struct Last {
    size: [u32; 2],
    /// So many in a row were of that size.
    times: u32,
    profile: usize,
}

/// The game's clock went to another hour then, and what was kept went so many times since.
struct Jumped {
    at: Instant,
    times: usize,
}

/// When that goes, in milliseconds after such a jump.
const FOLLOWS: [u64; 6] = [0, 1500, 4000, 8000, 14000, 22000];

#[derive(Clone, Copy)]
pub(super) struct ClearedTiles {
    pub(super) frame: u64,
    pub(super) views: [Option<(u64, u64)>; 2],
}

impl ClearedTiles {
    pub(super) fn contains(&self, address: u64) -> bool {
        self.views.iter().flatten().any(|&(base, bytes)| {
            base != 0 && address.checked_sub(base).is_some_and(|offset| {
                matches!(offset, 0 | 32 | 64 | 96) && offset + 12 <= bytes
            })
        })
    }

    pub(super) fn skip(&self, program: Option<u64>, address: u64, frames: u64) -> bool {
        self.frame == frames && program.is_some_and(|h| places::hash::MIRROR_TRACES.contains(&h))
            && self.contains(address) && pruning() && HERE.replaces_light(frames)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ClearedProbes {
    pub(super) frame: u64,
    pub(super) base: u64,
    pub(super) count: u32,
}

struct FrameCleared {
    tiles: [Option<ClearedTiles>; 2],
    probes: [Option<ClearedProbes>; 2],
}

pub(super) struct Here {
    /// An engine is there, and nothing that lasts stands against it.
    open: AtomicBool,
    /// Something is held, or a thread is at work.
    any: AtomicBool,
    // Readers cover recording, including any list opened after looking up the tracer.
    // The writer timestamps retirement only once all such lists have begun.
    tracer: RwLock<Option<Box<Tracer>>>,
    house: Mutex<House>,
    named: Mutex<Option<Named>>,
    last: Mutex<Last>,
    /// The game's clock when it was last told, in minutes of its day and plus one (0: not yet), and since when it is another hour.
    clock: AtomicU32,
    jumped: Mutex<Option<Jumped>>,
    /// The left half of this frame stays the engine's ([`settings::split`], looked at once a frame: what is left out and what the programs are told go together).
    split: AtomicBool,
    /// The last frame whose light was ours, plus one (0: the engine's is).
    ran: AtomicU64,
    /// Full picture confirmed at the frame boundary, never just a pending toggle.
    driving: AtomicBool,
    /// The same for what water mirrors.
    water: AtomicU64,
    /// The size of the last picture DLSS made larger (width above, height below), and the last frame Ray Reconstruction made, plus one.
    picture: AtomicU64,
    denoised: AtomicU64,
    /// Why the light is not ours, although it is asked for.
    why: Mutex<Option<String>>,
    pub(super) counts: Counts,
    cleared: Mutex<FrameCleared>,
    looks: Mutex<Option<looks::Look>>,
}

pub(super) static HERE: Here = Here::new();

/// Keeps a single tracer and its guide resources published until the last recording step.
pub(super) struct Recording<'a, T = Tracer>(RwLockReadGuard<'a, Option<Box<T>>>);

impl<'a, T> Recording<'a, T> {
    fn acquire(slot: &'a RwLock<Option<Box<T>>>, open: &AtomicBool) -> Option<Self> {
        let tracer = slot.read().unwrap_or_else(|e| e.into_inner());
        (open.load(Relaxed) && tracer.is_some()).then_some(Self(tracer))
    }
}

impl<T> std::ops::Deref for Recording<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.0.as_deref().expect("a recording owns a live tracer")
    }
}

/// Whether recorders have to look at what they dispatch and draw.
#[inline]
pub(super) fn open() -> bool {
    HERE.open.load(Relaxed)
}

/// [`places::hash::SUN_LAST`] and the programs of [`tracer::JOBS`], in one row: it is looked through for each dispatch.
const KNOWN: [u64; tracer::JOBS.len() + 1] = {
    let mut all = [places::hash::SUN_LAST; tracer::JOBS.len() + 1];
    let mut i = 0;
    while i < tracer::JOBS.len() {
        all[i] = tracer::JOBS[i].0.hash;
        i += 1;
    }
    all
};

/// Whether something of ours is to be done at this program of the engine's.
pub(super) fn knows(program: u64) -> bool {
    KNOWN.contains(&program)
}

/// The engine ended a frame.
pub(super) fn frame(r: &Renderer) {
    if settings::on() || HERE.any.load(Relaxed) {
        HERE.turn(r);
    }
}

/// DLSS made a picture larger, from this size; `denoised`: Ray Reconstruction did.
pub(super) fn pictured(render: [u32; 2], frames: u64, denoised: bool) {
    HERE.pictured(render, frames, denoised);
}

/// What the game's clock shows, after each update of its scripts once the player has wanted the light of paths: also while it is off then, so that time
/// that only went by is no jump when it is on again, and a jump is known with its time.
pub(crate) fn clock(hours: u32, minutes: u32) {
    HERE.clock(hours, minutes);
}

/// Its memory and programs are there: turned on, it needs a frame or two.
pub(crate) fn ready() -> bool {
    HERE.tracer.read().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// The light on the screen is ours.
pub(crate) fn runs() -> bool {
    HERE.ran.load(Relaxed) != 0
}

pub(super) fn pruning() -> bool {
    HERE.driving.load(Relaxed) && open() && runs() && !HERE.split() && settings::prune()
}

/// What windows mirror is ours in the whole picture: the engine's rays for that are drawn over.
pub(super) fn has_the_panes() -> bool {
    runs() && !HERE.split()
}

/// What it does now, for the menu.
pub(crate) fn status() -> String {
    if !settings::on() {
        return if settings::seen() { "Off now. End turns it on again" } else { "Off" }.into();
    }
    if HERE.ran.load(Relaxed) != 0 {
        return format!("On: {}", HERE.profile().name);
    }
    match &*held(&HERE.why) {
        Some(why) => format!("Not yet: {why}"),
        None => "On from the next frame".into(),
    }
}

/// What it did, behind what else the log says of the frames; nothing if it was never asked for.
pub(super) fn line() -> String {
    if HERE.counts.ours.load(Relaxed) + HERE.counts.theirs.load(Relaxed) == 0 { String::new() } else { HERE.line() }
}

impl Here {
    const fn new() -> Here {
        Here {
            open: AtomicBool::new(false),
            any: AtomicBool::new(false),
            tracer: RwLock::new(None),
            house: Mutex::new(House { making: None, old: Vec::new(), refused: None, idle: None }),
            named: Mutex::new(None),
            last: Mutex::new(Last { size: [0; 2], times: 0, profile: 0 }),
            clock: AtomicU32::new(0),
            jumped: Mutex::new(None),
            split: AtomicBool::new(false),
            ran: AtomicU64::new(0),
            driving: AtomicBool::new(false),
            water: AtomicU64::new(0),
            picture: AtomicU64::new(0),
            denoised: AtomicU64::new(0),
            why: Mutex::new(None),
            counts: Counts {
                ours: AtomicU64::new(0),
                theirs: AtomicU64::new(0),
                anew: AtomicU64::new(0),
                glass: AtomicU64::new(0),
                water: AtomicU64::new(0),
                sun: AtomicU64::new(0),
                lamps: AtomicU64::new(0),
                guides: AtomicU64::new(0),
                pruned: [const { AtomicU64::new(0) }; 5],
                mirror_seen: AtomicU64::new(0),
                tiles_zeroed: AtomicU64::new(0),
                probes_marked: AtomicU64::new(0),
                paths_compute: AtomicU64::new(0),
                paths_beside: AtomicU64::new(0),
                paths_graphics: AtomicU64::new(0),
            },
            cleared: Mutex::new(FrameCleared { tiles: [None; 2], probes: [None; 2] }),
            looks: Mutex::new(None),
        }
    }

    /// Whether the light of the frames recorded now is ours: the last gather made it, and not long ago. (What the engine records before a frame's gather,
    /// or beside it, goes by the one before.)
    pub(super) fn runs(&self, frames: u64) -> bool {
        let ran = self.ran.load(Relaxed);
        ran != 0 && (frames + 1).abs_diff(ran) <= BESIDE
    }
    /// What water mirrors is made in this frame, for the engine's last pass over that.
    pub(super) fn water_made(&self, frames: u64) {
        self.water.store(frames + 1, Relaxed);
    }
    pub(super) fn has_water(&self, frames: u64) -> bool {
        let made = self.water.load(Relaxed);
        made != 0 && (frames + 1).abs_diff(made) <= 1
    }
    pub(super) fn tracer(&self) -> Option<Recording<'_>> {
        Recording::acquire(&self.tracer, &self.open)
    }

    // Called under the publication write lock. A late gather cannot republish the
    // previous world's state, even on a quick off/on that reuses the allocation.
    fn reset_world(&self) {
        self.ran.store(0, Relaxed);
        self.water.store(0, Relaxed);
        *held(&self.named) = None;
        held(&self.last).times = 0;
    }

    pub(super) fn profile(&self) -> &'static Profile {
        &PROFILES[settings::profile()]
    }
    /// The clock that the wind in the leaves goes by.
    pub(super) fn seconds(&self) -> f32 {
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        (START.elapsed().as_secs_f64() % 3600.0) as f32
    }

    fn pictured(&self, render: [u32; 2], frames: u64, denoised: bool) {
        self.picture.store(u64::from(render[0]) << 32 | u64::from(render[1]), Relaxed);
        self.denoised.store(if denoised { frames + 1 } else { 0 }, Relaxed);
    }
    fn picture(&self) -> Option<[u32; 2]> {
        let both = self.picture.load(Relaxed);
        (both != 0).then_some([(both >> 32) as u32, both as u32])
    }

    // ---- What lasts ------------------------------------------------------------------------------------------------------------------------

    /// Which of [`world::SIZES`] the light can be ours with, or what stands against it.
    fn wanted(&self, r: &Renderer) -> Result<usize, String> {
        if !programs::there() {
            return Err("this build has no programs for it (it was made without dxc)".into());
        }
        if !r.rays.on() || !card::traces() {
            return Err("it needs a card that traces rays, and ray tracing on".into());
        }
        if !rr::is_offered() {
            return Err("it needs Ray Reconstruction, which this card or its driver does not have".into());
        }
        if !rr::asked() {
            return Err("it needs Ray Reconstruction: turn it on".into());
        }
        if !super::upscaler::may_be_dlss() {
            return Err("it needs DLSS as the upscaler".into());
        }
        if !rr::enabled() {
            return Err("it needs Ray Reconstruction, which has given up until the next start".into());
        }
        if rr::paused() {
            return Err("it waits for Ray Reconstruction, which tries again in a moment".into());
        }
        if super::pt::is_active() {
            return Err("Tequila's own Path Tracing is on: turn that off".into());
        }
        if super::raw_shadows::asked() {
            return Err("Ray Reconstruction makes the shadows: turn raw shadows off".into());
        }
        let picture = self.picture().ok_or("it waits for the first picture of the game's world")?;
        Ok(world::room(picture, tracer::memory())?)
    }

    /// Once a frame: memory and programs come when they are wanted and go when they are not.
    fn turn(&self, r: &Renderer) {
        let mut house = held(&self.house);
        house.old.retain(|(since, _)| !r.lists.through(*since));
        looks::tell(&self.looks, |since| r.lists.through(since));
        let on = settings::on();
        let wanted = if on { self.wanted(r) } else { Err(String::new()) };
        let mut current = self.tracer.write().unwrap_or_else(|e| e.into_inner());
        self.split.store(settings::split(), Relaxed);
        let guides = guides::frame(|since| r.lists.through(since));
        if let Some(making) = house.making.take_if(|m| m.thread.is_finished()) {
            match making.thread.join().unwrap_or_else(|_| Err("the thread that made it broke off".into())) {
                Ok(tracer) => {
                    tracing::info!("VIPT: ready, for up to {} pixels, with {} MiB", world::SIZES[tracer.level], world::size_for(world::SIZES[tracer.level]) >> 20);
                    self.reset_world();
                    let before = current.replace(Box::new(tracer));
                    house.old.extend(before.map(|e| (Instant::now(), e)));
                }
                Err(why) if !making.given_up.load(Relaxed) => {
                    tracing::warn!("VIPT: not to be had: {why}");
                    house.refused = Some((making.level, why));
                }
                Err(_) => {}
            }
        }
        if !on {
            // (Turned on again, it is tried again.)
            house.refused = None;
        }
        let have = current.as_ref().map(|e| e.level);
        let open = match &wanted {
            Ok(level) => {
                house.idle = None;
                let ready = have.is_some_and(|have| have >= *level);
                if !ready {
                    let refused = house.refused.as_ref().filter(|r| r.0 == *level).map(|r| r.1.clone());
                    let why = match (refused, have) {
                        (Some(why), _) => format!("the card or its driver refused it ({why})"),
                        (None, None) => "its programs are being made: longer the first time".into(),
                        (None, Some(_)) => "it makes room for a larger picture".into(),
                    };
                    if house.making.is_none() && house.refused.as_ref().is_none_or(|r| r.0 != *level) {
                        house.making = Some(make(&r.device, *level));
                    }
                    self.stands_back(why);
                }
                ready
            }
            Err(why) => {
                self.stands_back(why.clone());
                if house.idle.get_or_insert_with(Instant::now).elapsed() >= stays(on, settings::is_off_for_now()) {
                    if let Some(making) = &house.making {
                        making.given_up.store(true, Relaxed);
                    }
                    let old = current.take();
                    if old.is_some() {
                        guides::leave();
                    }
                    house.old.extend(old.map(|e| (Instant::now(), e)));
                    house.refused = None;
                }
                false
            }
        };
        if !open && self.open.load(Relaxed) {
            self.reset_world();
        }
        self.open.store(open, Relaxed);
        let frame = r.space.frames() + 1;
        let recent = |at: u64| at != 0 && frame.abs_diff(at) <= 1;
        self.driving.store(open && !self.split() && recent(self.ran.load(Relaxed)) && recent(self.denoised.load(Relaxed)), Relaxed);
        let has_tracer = current.is_some();
        drop(current);
        if settings::owes() {
            let refused = matches!(&wanted, Ok(level) if house.refused.as_ref().is_some_and(|r| r.0 == *level));
            if let Some(news) = self.news(wanted.as_ref().err(), refused) {
                settings::told();
                crate::panels::brief(&news);
            }
        }
        let holds = has_tracer || held(&self.looks).is_some() || house.making.is_some() || !house.old.is_empty();
        let any = guides || holds || house.refused.is_some();
        self.any.store(any, Relaxed);
    }

    /// What a key that turned it on came to. (None: that is not known yet.)
    fn news(&self, against: Option<&String>, refused: bool) -> Option<String> {
        match against {
            Some(why) if !why.is_empty() => Some(format!("VIPT: {why}")),
            _ if refused => Some("VIPT: the card or its driver refused it".into()),
            _ if self.ran.load(Relaxed) == 0 => None,
            _ => Some(if self.split() { BOTH } else { WHOLE }.into()),
        }
    }

    /// The engine's own light stays, for this reason. (None: it is off.)
    fn stands_back(&self, why: String) {
        self.driving.store(false, Relaxed);
        self.ran.store(0, Relaxed);
        crate::engine::csm_tuning::sync_vipt_state();
        let mut last = held(&self.why);
        let why = (!why.is_empty()).then_some(why);
        if *last != why {
            if let Some(why) = &why {
                tracing::info!("VIPT: the game's own light stays: {why}");
            }
            *last = why;
        }
    }

    // ---- A frame ---------------------------------------------------------------------------------------------------------------------------

    /// The engine's rays of a frame go through these near scenes (0: there is none).
    pub(super) fn scenes_said(&self, frame: u64, at: [u64; 2]) {
        *held(&self.named) = Some(Named { frame, at });
    }

    /// Those scenes, if the card has them built and they are of these frames.
    pub(super) fn scenes(&self, rays: &Rays, frames: u64) -> Result<Scenes, String> {
        if super::renewed::normals::vipt_waits() {
            return Err("its rays need more of every triangle than is kept in this run. Leave it on in the menu and start the game again".into());
        }
        let named = (*held(&self.named)).ok_or("the game has not said which structures its rays go through")?;
        choose(named, frames, |at| rays.built_instances(at).map(|place| rays.pool() + place))
    }

    /// Whether this frame can be ours, and what it begins with. `size`: of the depth its gather reads.
    pub(super) fn begins(&self, level: usize, size: [u32; 2], frames: u64) -> Result<Begins, String> {
        let denoised = self.denoised.load(Relaxed);
        if denoised == 0 || (frames + 1).saturating_sub(denoised) > UNSEEN {
            return Err("Ray Reconstruction did not make the last pictures".into());
        }
        if size.contains(&0) || world::pixels(size) > world::SIZES[level] {
            return Err(format!("a picture of {} x {} has no room in the memory there is", size[0], size[1]));
        }
        let profile = settings::profile();
        let mut last = held(&self.last);
        let same = last.size == size && last.profile == profile;
        *last = Last { size, profile, times: if last.size == size { last.times.saturating_add(1) } else { 1 } };
        // (The programs see themselves that a picture has another size than the last one.)
        let anew = self.hour_is_new(Instant::now()) | !same | !self.runs(frames);
        if anew {
            self.counts.count(&self.counts.anew);
        }
        Ok(Begins { groups: world::cover(size), profile: &PROFILES[profile], anew })
    }

    /// Groups of 8 x 8 for passes in other lists than the gather's, which may be of the frame before it or after: as few as cover the picture once its size
    /// stands, before that as many as there can be. (The programs know the size, and leave alone what is outside.)
    pub(super) fn groups(&self, level: usize) -> [u32; 2] {
        let last = *held(&self.last);
        if last.times >= STANDS && self.picture() == Some(last.size) { world::cover(last.size) } else { world::most(level, last.size) }
    }

    pub(super) fn split(&self) -> bool {
        self.split.load(Relaxed)
    }

    /// Whether VIPT replaces the engine's light across the full picture.
    pub(super) fn replaces_light(&self, frames: u64) -> bool {
        self.runs(frames) && !self.split()
    }

    /// A night slept through, or a time picked in the trainer: the light kept on walls and in the haze is that of another hour, and what is seldom looked at
    /// would keep it for a minute and more.
    fn clock(&self, hours: u32, minutes: u32) {
        const DAY: u32 = 24 * 60;
        const JUMP: u32 = 20;
        let now = (hours * 60 + minutes) % DAY;
        let gone = match self.clock.swap(now + 1, Relaxed) {
            0 => 0,
            was => (now + DAY - (was - 1)) % DAY,
        };
        if gone.min(DAY - gone) > JUMP {
            *held(&self.jumped) = Some(Jumped { at: Instant::now(), times: 0 });
        }
    }

    /// Whether what is kept has to go for that. The game's sky and lamps take a while to follow its clock, so it goes several times ([`FOLLOWS`]).
    fn hour_is_new(&self, now: Instant) -> bool {
        let mut jumped = held(&self.jumped);
        let Some(j) = jumped.as_mut() else { return false };
        let due = FOLLOWS.iter().take_while(|&&ms| now.saturating_duration_since(j.at) >= Duration::from_millis(ms)).count();
        let anew = due > j.times;
        j.times = due;
        if due == FOLLOWS.len() {
            *jumped = None;
        }
        anew
    }

    /// The gather of a frame has the light of ours, or why it has not.
    pub(super) fn gathered(&self, frames: u64, made: Result<(), String>) {
        match made {
            Ok(()) => {
                self.ran.store(frames + 1, Relaxed);
                if self.counts.ours.fetch_add(1, Relaxed) == 0 {
                    tracing::info!("VIPT: the light is ours, {}", self.profile().name);
                }
                *held(&self.why) = None;
            }
            Err(why) => {
                self.counts.count(&self.counts.theirs);
                self.stands_back(why);
            }
        }
    }

    pub(super) fn note_tiles(&self, tiles: ClearedTiles) {
        held(&self.cleared).tiles[(tiles.frame & 1) as usize] = Some(tiles);
    }

    pub(super) fn note_probes(&self, probes: ClearedProbes) {
        held(&self.cleared).probes[(probes.frame & 1) as usize] = Some(probes);
    }

    pub(super) fn tiles_for(&self, frame: u64) -> Option<ClearedTiles> {
        held(&self.cleared).tiles[(frame & 1) as usize].filter(|t| t.frame == frame)
    }

    pub(super) fn probes_for(&self, frame: u64) -> Option<ClearedProbes> {
        held(&self.cleared).probes[(frame & 1) as usize].filter(|p| p.frame == frame)
    }

    /// Now and then, what the programs counted is copied for the log.
    pub(super) fn look_back(&self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, tracer: &Tracer, frames: u64) {
        looks::ask(&self.looks, device, list, tracer, frames);
    }

    /// The counters in a few words.
    fn line(&self) -> String {
        let n = |v: &AtomicU64| v.load(Relaxed);
        let c = &self.counts;
        let (bounces, half, cells) = settings::paths_tuning(self.profile());
        format!(
            "; VIPT: {} frames of ours, {} of the game's, {} begun anew; sun {}, glass {}, water {}, draws of lamps {}, pictures with our guides {}, pruned=(m={}, p={}, w={}, g={}, l={}) rtao_held={} prune={} mirror_seen={} tiles_zeroed={} probes_marked={} paths_q=(c={}, b={}, g={}) tune=(b={}, half={}, cells={}k, vanilla_sun={}) scoped_barriers={} skip_even={}",
            n(&c.ours),
            n(&c.theirs),
            n(&c.anew),
            n(&c.sun),
            n(&c.glass),
            n(&c.water),
            n(&c.lamps),
            n(&c.guides),
            n(&c.pruned[0]), n(&c.pruned[1]), n(&c.pruned[2]), n(&c.pruned[3]), n(&c.pruned[4]),
            super::pt::vipt_holds_rtao(), pruning(), n(&c.mirror_seen), n(&c.tiles_zeroed), n(&c.probes_marked),
            n(&c.paths_compute), n(&c.paths_beside), n(&c.paths_graphics),
            bounces, half, cells, settings::vanilla_sun(),
            settings::scoped_barriers(), settings::skip_even(),
        )
    }
}

/// How long memory that is of no use stays.
fn stays(on: bool, off_for_now: bool) -> Duration {
    match (on, off_for_now) {
        (true, _) => IDLE,
        (false, true) => COMPARES,
        (false, false) => Duration::ZERO,
    }
}

/// What the rays may go through of what was named. `there`: where the triangles of its instances are, for a structure that is built.
fn choose(named: Named, frames: u64, there: impl Fn(u64) -> Option<u64>) -> Result<Scenes, String> {
    if frames.abs_diff(named.frame) > BESIDE {
        return Err("the structures the game named are of a frame long gone".into());
    }
    let built = |at: u64| there(at).filter(|_| at != 0);
    let [first, second] = named.at;
    let triangles = built(first).ok_or("the structure of what stands near is not built")?;
    // (Named twice, everything would be hit twice.)
    let other = built(second).filter(|_| second != first);
    Ok(Scenes { at: [first, if other.is_some() { second } else { first }], instances: [triangles, other.unwrap_or(triangles)], second: other.is_some() })
}

fn make(device: &ID3D12Device, level: usize) -> Making {
    let given_up = Arc::new(AtomicBool::new(false));
    let (device, over) = (device.clone(), given_up.clone());
    let work = move || {
        let began = Instant::now();
        let made = Tracer::make(&device, level, &|| over.load(Relaxed));
        tracing::info!("VIPT: {} after {} ms", if made.is_ok() { "made" } else { "broken off" }, began.elapsed().as_millis());
        made
    };
    Making { level, given_up, thread: std::thread::spawn(work) }
}

#[cfg(test)]
mod fixes_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod passes_tests;
