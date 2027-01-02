//! Puts the renderer together and in the engine's place (`docs/PC_RENDER.md`, "Switches").
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;

use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};

use super::ahead::{Drawn, OFTEN, Wanted, often_split};
use super::broken::Broken;
use super::card;
use super::compiled::{self, Compiled};
use super::created;
use super::device::{self, Device, Parts};
use super::driver;
use super::engine::Engine;
use super::files::Files;
use super::frames;
use super::handles;
use super::hooks;
use super::met::Met;
use super::objects::Objects;
use super::pace::Pace;
use super::pack::Pack;
use super::pipelines::{Pipelines, kept_here};
use super::slow;
use super::preload::{Preload, likely};
use super::prepare;
use super::programs::Programs;
use super::raw;
use super::raw_shadows;
use super::recorder::{Renderer, ScratchSweep};
use super::sampler_places::{self, Held};
use super::screen::{Asked, Screen};
use super::space::Space;
use super::submit::Submission;
use super::textures::Textures;
use super::views::{Views, Writer};
use crate::panels::building;
use crate::system::window;

/// The buffer of the tables' words: one for every persistent view, twice, and what draws of [`super::space`]'s frames in flight need besides.
const TABLES: u64 = 64 << 20;
/// The same where little is set aside for good (`LARP_PC_FIXED_ROOM_SMALL`, from Xiaohu v4.2.3, GPL-3.0-or-later). The views' words take 4.7 MiB. Of the
/// 64 KiB pieces behind them 110 in a frame were the most in any log of Xiaohu's, and five frames' have to be there at once: here are 565.
const SMALL_TABLES: u64 = 40 << 20;
/// Threads that make pipelines.
const PIPELINE_THREADS: usize = 8;
/// So many of them on this PC: more help only where a first start has nothing prepared, and all but two sleep otherwise.
fn pipeline_threads() -> usize {
    let processors = std::thread::available_parallelism().map_or(PIPELINE_THREADS, |n| n.get());
    super::pipelines::threads_asked(processors).unwrap_or((processors - processors / 4).max(PIPELINE_THREADS))
}
/// Threads that lay out textures which came whole with their resource.
const LOAD_THREADS: usize = 2;
/// How long a draw waits for its pipeline before it is left out. (Some take the driver five seconds on a processor of their own, and longer beside others.)
const WAIT: Duration = Duration::from_secs(60);
/// A turn of the pipelines ([`Pipelines::turn`]).
const TURN: Duration = Duration::from_secs(1);

/// So often in a run the threads of a game that stands still are told of: each time is some hundred stacks.
const STACKS: u32 = 3;

/// What is told of a game that stands still, behind the first line about it. Nobody can say what it waits for but its threads, and the engine's own
/// end ten seconds later shows only the one that looked at the clock.
struct Standing {
    /// How many times its threads are still told of. `LARP_STALL_STACKS=0`: never.
    stacks: u32,
}

impl Standing {
    fn asked(value: Option<&str>) -> Standing {
        let off = value.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        Standing { stacks: if off { 0 } else { STACKS } }
    }

    /// Whether they are told of now. (A frame that waits for pipelines is no riddle.)
    fn stacks(&mut self, pipelines: u64) -> bool {
        let now = pipelines == 0 && self.stacks > 0;
        self.stacks -= u32::from(now);
        now
    }
}

/// The queues first, which only asks fences, then the threads, and the driver last: asked about a card that hangs, it may never answer.
fn tell_standing(stacks: bool, queues: impl FnOnce() -> String, threads: impl FnOnce(), card: impl FnOnce() -> String, mut say: impl FnMut(&str)) {
    say(&format!("while the game stands still {}", queues()));
    if stacks {
        say("the game stands still, and this is where its threads are (LARP_STALL_STACKS=0: not told):");
        threads();
    }
    say(&format!("while the game stands still {}", card()));
}

/// How much of the pool of what is streamed is in use, and how large it is: the engine's own figures (`system/streamed.rs`, `place`), read without the
/// pool's lock, which a thread that stands still may have.
fn streamed(base: usize) -> [u64; 2] {
    const USED: usize = 0x98D_26D8;
    const BUDGET: usize = 0x9C3_E060;
    // SAFETY: eight bytes each at addresses of eight's multiple, in the image of this build, which stays; the engine reads and writes them as words too.
    [USED, BUDGET].map(|rva| unsafe { AtomicU64::from_ptr((base + rva) as *mut u64) }.load(Ordering::Relaxed))
}

/// Where this renderer finds its things.
#[derive(Clone)]
pub struct Places {
    /// The pack with the PC programs ([`super::pack`]). Beside it, with the ending `pipelines`, lies the list of the engine's pipelines.
    pub programs: PathBuf,
    /// The folder for what is kept of pipelines from run to run.
    pub pipelines: PathBuf,
}

/// The folder for what is kept of pipelines (`LARP_PC_RENDER_KEEP=0`: nothing is).
pub(super) fn folder(places: &Places) -> Option<PathBuf> {
    let kept = !std::env::var("LARP_PC_RENDER_KEEP").is_ok_and(|v| v.trim() == "0");
    kept.then(|| places.pipelines.join("pc"))
}

/// The lists of the engine's pipelines: what it was seen to create anywhere, a file beside the pack; what else it created on this PC ([`met`]), also
/// with the renderer before this one. (A few are created only where the game needs them, so no single run knows them all.)
pub(super) fn known(places: &Places) -> Vec<PathBuf> {
    vec![places.programs.with_extension("pipelines"), prepare::own_list(places), places.pipelines.join("created-pipelines.bin")]
}

/// What the driver made of pipelines in earlier runs, and what those drew with. Without a folder, or if somebody else is at its files, the renderer
/// does without: all is compiled at its first use.
/// And whether all of it is to be compiled anew.
pub(super) fn kept(device: &ID3D12Device, queue: &ID3D12CommandQueue, folder: Option<&Path>, windows_cache: bool) -> (Option<Compiled>, Option<Drawn>, Vec<Wanted>, bool) {
    let Some(folder) = folder else { return (None, None, Vec::new(), false) };
    let say = |why: String| tracing::warn!(why, "PC renderer: pipelines are not kept");
    // The sampler check can already load a cached compute pipeline.
    let off = driver::configure_cache(device, windows_cache);
    let open = || {
        let head = compiled::card(device)?;
        let all = Compiled::open(folder, head).or_else(|why| {
            let read = Compiled::open_to_read(folder, head).map_err(|_| why.clone())?;
            tracing::warn!(why, "PC renderer: another program is at the compiled pipelines: the {} there are used, and new ones are not kept in this run", read.len());
            Ok::<_, String>(read)
        })?;
        Ok::<_, String>((sampler_places::hold(device, queue, folder)?, all))
    };
    let mut anew = false;
    let compiled = open().and_then(|(held, all)| {
        let Held::Rebuild(why) = held else { return Ok(all) };
        if !all.keeps() {
            return Err(format!("{why}; the compiled pipelines are read-only because another program holds them"));
        }
        tracing::warn!(why, "PC renderer: the kept pipelines are compiled anew");
        anew = true;
        drop(all);
        prepare::gone_from(folder, true).map_err(|e| format!("{}: {e}", folder.display()))?;
        match open()? {
            (Held::Good, all) => Ok(all),
            (Held::Rebuild(why), _) => Err(why),
        }
    });
    let compiled = compiled
        .inspect(|all| {
            let are = if all.keeps() { "kept" } else { "read" };
            tracing::info!(off, "PC renderer: compiled pipelines are {are} in {}; the driver's own cache", folder.display());
        })
        .map_err(say)
        .ok();
    match Drawn::open(folder) {
        Ok((drawn, before)) => (compiled, Some(drawn), before, anew),
        Err(why) => {
            say(why);
            (compiled, None, Vec::new(), anew)
        }
    }
}

/// The pipelines this driver's compiler crashes on, as far as that is known. The log names them.
pub(super) fn broken(device: &ID3D12Device, folder: Option<&Path>) -> Option<Broken> {
    let broken = Broken::open(folder?, &compiled::card(device).ok()?);
    broken.say();
    super::theirs::crashed_on(&broken);
    Some(broken)
}

/// Whether targets and depth rest in the graphics queue's own layout ([`Textures::on_one_queue`]): with AMD's cards, which gain by it (no other maker's
/// is known to), or as `LARP_PC_RENDER_NEAR` has it; never with a second queue.
fn rest_near(one_queue: bool, amds: bool, asked: Option<&str>) -> bool {
    one_queue
        && match asked.map(str::trim) {
            Some("0") => false,
            Some("1") => true,
            _ => amds,
        }
}

/// Replaces the engine's graphics functions. On an error the title must not be started: it would draw with half of each.
///
/// # Safety
/// `base` is where the build all of this is for is mapped, for good, and none of its code has run. Behind [`super::card`].
pub unsafe fn install(base: usize, places: &Places) -> Result<(), String> {
    let card::Card { device, graphics, .. } = card::get().ok_or("PC renderer: there is no device")?;
    let device = device.clone();
    let folder = folder(places);
    let began = Instant::now();
    let (came, windows_cache) = prepare::before_play(&device, places);
    let checked = Instant::now();
    let (compiled, drawn, before, anew) = kept(&device, graphics, folder.as_deref(), windows_cache);
    // What was prepared is gone if it had to be thrown away just now.
    let prepared = came == prepare::Came::Whole && !anew;
    let opened = Instant::now();
    crate::mods::profiles::start();
    let pack = Arc::new(Pack::open(&places.programs)?
        .with_others(std::env::var_os("LARP_PC_RENDER_SWAP").map(Into::into))
        .with_enhanced_gore(&places.programs)
        .with_profiles(&places.programs));
    let mapped = Instant::now();
    super::theirs::says(&pack);
    super::renewed::normals::settle(&pack);
    super::hdr::use_pack(&pack);
    super::map_resolution::install(&pack);
    // SAFETY: the caller's.
    unsafe { raw::install(base, &pack, &device) }?;
    let most = std::env::var("LARP_PC_RENDER_PIPELINES").ok().and_then(|v| v.trim().parse().ok()).unwrap_or_else(|| super::pipelines::roomier(kept_here(), super::pipelines::memory_here()));
    let preload = Preload::asked(most);
    let most = preload.stays(most);
    let evicts = std::env::var("LARP_COLD_PSO_EVICT").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"));
    let keep_graphics = super::pipelines::keep_graphics_asked();
    if keep_graphics {
        let total_gib = super::pipelines::memory_here() >> 30;
        if total_gib > 0 && total_gib < 48 {
            tracing::warn!(total_gib, "PC renderer: LARP_KEEP_GRAPHICS_PIPELINES=1 on <48 GiB RAM may increase memory pressure");
        } else {
            tracing::info!(total_gib, "PC renderer: keeping all warmed graphics pipelines resident (LARP_KEEP_GRAPHICS_PIPELINES=1)");
        }
    }
    let pipelines = Pipelines::with(&device, pack.clone(), pipeline_threads(), compiled)?
        .at_most(most)
        .drawn_stay(!evicts)
        .keep_graphics(keep_graphics)
        .compute_stays(super::pipelines::compute_stays_asked())
        .without(broken(&device, folder.as_deref()));
    let workers = Instant::now();
    super::limit::reserve();
    let space = Arc::new(Space::new(&device)?);
    // SAFETY: the image and its tracker globals stay mapped for the renderer's lifetime.
    let engine = unsafe { Engine::at(base) };
    let near = rest_near(crate::engine::threads::expanded(), card::radeon().is_some(), std::env::var("LARP_PC_RENDER_NEAR").ok().as_deref());
    tracing::info!("PC renderer: targets and depth rest in {}", if near { "the graphics queue's own layout" } else { "COMMON" });
    let textures = Arc::new(unsafe { Textures::with_trackers(&device, engine.trackers) }?.on_one_queue(near));
    let tables = Arc::new(space.near(if super::limit::in_pack(super::limit::SMALL_ROOMS) { SMALL_TABLES } else { TABLES })?);
    let files = Files::new(&device)?;
    let views = Views::new(&device, space.clone(), textures.clone(), tables, files.clone())?;
    let viewed = Instant::now();
    // A draw waits for its pipeline. What is left out may never come again: the engine fills tables its lighting divides by once, while it
    // starts, and draws into atlases when something appears.
    let wait = if std::env::var("LARP_PC_RENDER_WAIT").is_ok_and(|v| v.trim() == "0") { Duration::ZERO } else { WAIT };
    let wait_budget = super::programs::pipeline_wait_budget();
    if !wait.is_zero() {
        match wait_budget {
            Some(budget) => tracing::info!(
                budget_ms = budget.as_millis() as u64,
                "PC renderer: in-world graphics pipelines wait up to {} ms per frame before deferring (LARP_PIPELINE_WAIT_MS=0 blocks as before)",
                budget.as_millis()
            ),
            None => tracing::info!("PC renderer: LARP_PIPELINE_WAIT_MS=0: draws block until their pipeline is ready"),
        }
    }
    let programs = Programs::new(pipelines, Box::new(device::described), wait).with_wait_budget(wait_budget).noted_in(drawn);
    let seconds = if raw::armed() { raw::forms() } else { Vec::new() };
    let programs = programs.with_seconds(&[seconds, raw_shadows::wanted(), super::recorder::prove::asked(&pack)].concat());
    super::clock::start(&device);
    super::work::start(&device);
    super::trail::start(&device);
    {
        let space = space.clone();
        // Darner 667a533 (GPL-3.0-or-later). Snapshot the heap ranges, without
        // retaining the descriptor books or querying a device after removal.
        let heaps: Vec<_> = views.heaps().into_iter().filter_map(|heap| {
            let Some(heap) = heap else {
                tracing::warn!("PC renderer: a shader-visible descriptor heap is missing: reports of a crash will not name it");
                return None;
            };
            // SAFETY: plain queries on the renderer's live heaps and device.
            unsafe {
                let desc = heap.GetDesc();
                let what = if desc.Type == D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER { "samplers" } else { "views" };
                Some((heap.GetGPUDescriptorHandleForHeapStart().ptr, u64::from(device.GetDescriptorHandleIncrementSize(desc.Type)), desc.NumDescriptors, what))
            }
        }).collect();
        super::crash::ask(Box::new(move |va| space.what_is(va).or_else(|| super::crash::beside(va, &heaps))));
    }
    let lists = Arc::new(Submission::new(&device, graphics.clone(), space.mapper().clone())?);
    let screen = Arc::new(Screen::new(&device, lists.queue(0).clone(), textures.clone(), Box::new(Asked), |_| window::handle(), crate::panels::over)?);
    let met = Arc::new(Met::new(pack.clone()));
    let made: &'static Device = Box::leak(Device::new(Parts {
        objects: Objects::new(lists.clone(), screen.clone(), base),
        writer: Writer::new(views.clone(), engine.views),
        files: files.clone(),
        hears: views.clone(),
        met: met.clone(),
        // SAFETY: as above.
        memory: unsafe { crate::system::allocator(base) },
        pace: Pace::new(frames::most, frames::begins),
    }));
    super::libraries::device_is(made.address());
    let r = Arc::new(Renderer::new(&device, engine, space, textures, views.clone(), programs, lists.clone())?);
    let ms = |t: Duration| t.as_millis() as u64;
    tracing::info!(prepared, check_ms = ms(checked - began), cache_ms = ms(opened - checked), pack_ms = ms(mapped - opened),
        pipelines_ms = ms(workers - mapped), memory_views_ms = ms(viewed - workers), device_renderer_ms = ms(viewed.elapsed()),
        "loading: renderer setup on startup thread");
    super::rays_warm::start(&device, &r.rays);
    let thread = |name: String, f: Box<dyn FnOnce() + Send>| {
        std::thread::Builder::new().name(name).spawn(f).map(drop).map_err(|e| format!("PC renderer: a thread: {e}"))
    };
    {
        let f = files.clone();
        thread("pc-files".into(), Box::new(move || f.work()))?;
    }
    for i in 0..LOAD_THREADS {
        let f = files.clone();
        thread(format!("pc-loads-{i}"), Box::new(move || f.work_loads()))?;
    }
    // (The functions in place of its streaming name textures by handles, and write views of them without the device.)
    if !handles::answer(files, Writer::new(views, r.engine.views)) {
        return Err("PC renderer: it is there already".into());
    }
    let descriptions = Arc::new(known(places).into_iter().map(created::List::new).collect::<Vec<_>>());
    if let Some(folder) = folder {
        let (known, r) = (descriptions.clone(), r.clone());
        thread("pc-met".into(), Box::new(move || met.work(&folder, known, &|of| r.programs.soon(of))))?;
    }
    {
        let l = lists.clone();
        thread("pc-landed".into(), Box::new(move || l.work()))?;
        let l = lists.clone();
        thread("pc-lists".into(), Box::new(move || l.make_ready()))?;
    }
    {
        let (r, mapper) = (r.clone(), r.space.mapper().clone());
        thread("pc-memory".into(), Box::new(move || r.space.work()))?;
        thread("pc-mapping".into(), Box::new(move || mapper.work()))?;
    }
    {
        let (r, lists) = (r.clone(), lists.clone());
        let mut tell = std::env::var("LARP_PC_RENDER_LEARN").is_ok_and(|v| v.trim() == "0").then(|| device.clone());
        let turns = move || {
            let (mut driver_last, mut driver_threads) = (None, Default::default());
            let mut standing = Standing::asked(std::env::var("LARP_STALL_STACKS").ok().as_deref());
            let mut scratch = ScratchSweep::default();
            let (mut stall, mut paging) = (slow::Stall::asked(Instant::now()), slow::Paging::new(Instant::now()));
            for turn in 0u64.. {
                std::thread::sleep(TURN);
                if turn.is_multiple_of(5) {
                    driver::look(&mut driver_last);
                    driver::aside(&mut driver_threads);
                }
                if let Some(Err(why)) = tell.as_ref().map(driver::learnt_nothing) {
                    tracing::warn!(why, "PC renderer: the driver goes on learning");
                    tell = None;
                }
                // (Asked only of a frame that stands still. Nothing here may wait: not for the driver, and for no lock of the pool's.)
                let mut stands = None;
                let more = || {
                    let waiting = r.programs.waiting();
                    stands = Some(waiting);
                    let [used, room] = streamed(base).map(|bytes| bytes >> 20);
                    format!("{waiting} pipelines are waited for, the card has held somebody up for {:.0} s, {used} of {room} MiB of streamed memory are in use", slow::card_holds().as_secs_f64())
                };
                if let Some(line) = stall.look(super::frames::now(), Instant::now(), more) {
                    tracing::warn!("PC renderer: {line}");
                }
                if let Some(waiting) = stands {
                    let stacks = standing.stacks(waiting);
                    // (On a thread of its own: this one still has its turns to do if the driver does not answer.)
                    let lists = lists.clone();
                    let queues = move || format!("{}; {}", lists.standing(), super::cardawake::standing());
                    let tell = move || tell_standing(stacks, queues, larp_loader::dump_stacks, card::standing, |line| tracing::warn!("PC renderer: {line}"));
                    if let Err(e) = std::thread::Builder::new().name("pc-stall".into()).spawn(tell) {
                        tracing::warn!("PC renderer: no thread to look at the others: {e}");
                    }
                }
                if paging.room(super::frames::now(), slow::card_holds()) {
                    super::files_card::empties();
                    tracing::warn!("PC renderer: the card has taken nothing for some seconds; what of its memory nobody has goes back");
                }
                // SAFETY: a draw has a pipeline in its list, or is through with it, within microseconds; or the title stands still for good.
                unsafe { r.programs.turn(&|when| lists.through(when)) };
                r.sweep_scratch(&mut scratch, turn);
            }
        };
        thread("pc-pipelines".into(), Box::new(turns))?;
    }
    {
        let r = r.clone();
        let build = blake3::Hash::from_hex(crate::title::BUILD).ok();
        // SAFETY: the engine's own time of its last frame, eight bytes at an address of eight's multiple, there as long as the program is. It is only
        // ever stored to and compared.
        let beats = build.and_then(|build| larp_loader::watchdog_heartbeat(base, &build)).map(|at| unsafe { &*(at as *const AtomicU64) });
        let turns = move || {
            let mut since = None;
            let mut paging = slow::Paging::new(Instant::now());
            building::turns(&mut || {
                since = beats.and_then(|beats| alive(beats, r.programs.waiting(), since));
                if let Some(beats) = beats
                    && paging.gets_on(super::frames::now(), Instant::now(), slow::card_holds())
                {
                    beats.fetch_add(1, Ordering::Relaxed);
                }
                r.programs.waits()
            })
        };
        thread("pc-alive".into(), Box::new(turns))?;
    }
    if super::kin::wanted() {
        let (r, lists) = (r.clone(), descriptions.iter().map(|l| l.path.clone()).collect::<Vec<_>>());
        let before = before.clone();
        let follow = move || {
            // SAFETY: a plain call on the thread itself.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            r.programs.follow(|| {
                let began = Instant::now();
                let kin = super::kin::Listed::of(lists.iter().map(|l| l.as_path()), &before);
                drop((lists, before));
                tracing::info!(ms = began.elapsed().as_millis() as u64, "pc-kin: what stands beside what is known (LARP_SHADER_KIN=0: no guesses in play)");
                kin
            });
        };
        thread("pc-kin".into(), Box::new(follow))?;
    }
    // Nothing more is made ahead.
    let over = Arc::new(AtomicBool::new(false));
    {
        let (r, own, places, over) = (r.clone(), prepare::own_list(places), places.clone(), over.clone());
        let ahead = move || {
            let began = Instant::now();
            let compute = if prepared { 0 } else { r.programs.at_once(&prepare::alone(&pack)) };
            tracing::info!(prepared, compute, ms = ms(began.elapsed()), "pc-ahead: compute check and wait");
            if compute > 0 {
                tracing::info!("PC renderer: {compute} compute programs were not compiled before play: they are now, after {:.1} s", began.elapsed().as_secs_f64());
            }
            let there = r.programs.ahead(&before, 0);
            match driver::wake(&device) {
                Ok(took) => tracing::info!("PC renderer: the driver's compiler is awake after {:.0} ms", took.as_secs_f64() * 1000.0),
                Err(why) => tracing::warn!(why, "PC renderer: the driver's compiler was not woken"),
            }
            // Queue #47's driving-stall and met.bin entries before speculative compute programs so a long drawn.bin cannot push them out.
            let lookup = Instant::now();
            let all = || descriptions.iter().filter_map(|list| list.get().ok()).flatten().chain(prepare::met(&pack));
            let (priority, mut others) = often_split(OFTEN, all(), &before);
            tracing::info!(ms = lookup.elapsed().as_millis() as u64, priority = priority.len(), others = others.len(), "pc-ahead: looked up frequent pipelines");
            let with_priority = r.programs.ahead(&priority, there);
            // All programs of compute, those first that are often drawn with. There is a set number of them, and they take longest: on a drive of
            // three minutes (12-27, Ryzen 5 7535HS, RTX 4050, 16 GB) 119 of the 127 pipelines that draws stood still for and no list had were of these.
            let mut named = [&before[..], &priority[..with_priority - there]].concat();
            let compute = super::ahead::rest_of_compute(prepare::alone(&pack), &named);
            let roomy = super::pipelines::memory_here() >= super::pipelines::PRELOAD_MIN_RAM;
            let with_compute = if prepared && roomy { r.programs.ahead(&compute, with_priority) } else { with_priority };
            tracing::info!("PC renderer: {} of {} compute programs not drawn with yet are made ahead", with_compute - with_priority, compute.len());
            let queued_compute = &compute[..with_compute - with_priority];
            if !queued_compute.is_empty() {
                let seen: std::collections::HashSet<_> = queued_compute.iter().map(|(p, quad)| super::ahead::name_of(p, *quad)).collect();
                others.retain(|(p, quad)| !seen.contains(&super::ahead::name_of(p, *quad)));
                named.extend_from_slice(queued_compute);
            }
            let now = r.programs.ahead(&others, with_compute);
            tracing::info!("PC renderer: {there} pipelines of earlier runs, {} priority, {} compute, and {} of {} that are often drawn with are made ahead; {} MiB of memory are free",
                with_priority - there, with_compute - with_priority, now - with_compute, others.len(), super::pipelines::memory_free() >> 20);
            let new = descriptions.iter().find(|l| l.path == own).and_then(|l| l.get().ok()).map_or(0, |all| r.programs.keep(all));
            if new > 0 {
                tracing::info!("PC renderer: {new} pipelines the last runs met are compiled and kept");
            }
            // (Without the step before play most of the others are not on disk, and each would be a compile.)
            let room = if prepared { preload.room(now) } else { 0 };
            let more = if room > 0 { likely(all().cloned().collect(), [&named[..], &others].concat(), room) } else { Vec::new() };
            drop(descriptions);
            if !more.is_empty() {
                preload.fill(&r.programs, more);
            }
            over.store(true, Ordering::Release);
            if prepare::has_rest(came) {
                prepare::beside_play(&device, &places, &pack, &r.programs.pipelines, before);
            }
        };
        thread("pc-ahead".into(), Box::new(ahead))?;
    }
    super::looks::start().map_err(|e| format!("PC renderer: a thread: {e}"))?;
    super::busy::start().map_err(|e| format!("PC renderer: a thread: {e}"))?;
    if prepared {
        preload.wait(&r.programs, &over);
    }
    // SAFETY: as above, and no code of the title runs yet.
    #[cfg(retail_pt_hooks)]
    unsafe { super::pt::backend::register(base)?; }
    // Resolve an explicit request even on a build where the verified title
    // bridge is unavailable. Do not keep requesting a reset for a missing hook.
    if super::pt::switch_pending() {
        super::pt::on_frame_reset(super::rr::on() && super::upscaler::who() == super::upscaler::Who::Dlss);
    }
    // (The picture is the same without it: nobody would know.)
    if let Some((_, why)) = super::pt::suspended() {
        crate::panels::notice("Path Tracing is not running", why);
    }
    install_watched(
        &r,
        |renderer| unsafe { hooks::install(base, renderer.clone(), lists, screen, made) },
        |renderer| super::rr::watch(renderer),
    ).map_err(|e| format!("PC renderer: {e}"))?;
    tracing::info!("PC renderer: it is in the engine's place");
    Ok(())
}

/// Complete installation before binding the renderer's queues to the retirement monitor.
pub(super) fn install_watched<T>(renderer: &T, install: impl FnOnce(&T) -> Result<(), String>, watch: impl FnOnce(&T)) -> Result<(), String> {
    install(renderer)?;
    watch(renderer);
    Ok(())
}

/// The engine ends itself when none of its frames got anywhere for 30 seconds. A draw waits for its pipeline, and where a world is entered for the
/// first time on a PC that has none of them yet, one frame waits for hundreds, half a minute and more. So the engine is told that it gets on for as long
/// as pipelines are being made; when none is, a frame that stands still ends it as before, unless it is the card that holds it up
/// ([`slow::Paging`]). Returns since when they are made without a pause.
fn alive(beats: &AtomicU64, waiting: u64, since: Option<Instant>) -> Option<Instant> {
    if waiting == 0 {
        if let Some(began) = since.filter(|s| s.elapsed() >= Duration::from_secs(10)) {
            tracing::info!("PC renderer: pipelines were being made for {:.0} s without a pause; they are there now", began.elapsed().as_secs_f64());
        }
        return None;
    }
    beats.fetch_add(1, Ordering::Relaxed);
    since.or_else(|| Some(Instant::now()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_rest_near_with_amds_cards_and_never_beside_a_second_queue() {
        assert_eq!([true, false].map(|amds| rest_near(true, amds, None)), [true, false]);
        assert_eq!([("0", true), ("1", false), (" 1 ", false), ("what", true)].map(|(asked, amds)| rest_near(true, amds, Some(asked))), [false, true, true, true]);
        assert!(![None, Some("1")].iter().any(|&asked| rest_near(false, true, asked)));
    }

    #[test]
    fn the_driver_is_asked_last_about_a_game_that_stands_still() {
        let told = std::cell::RefCell::new(Vec::new());
        let tell = |stacks| {
            told.take();
            let threads = || told.borrow_mut().push("threads".to_owned());
            let card = || {
                told.borrow_mut().push("driver".to_owned());
                "it hangs".to_owned()
            };
            let queues = || {
                told.borrow_mut().push("queues".to_owned());
                "they wait".to_owned()
            };
            tell_standing(stacks, queues, threads, card, |line| told.borrow_mut().push(line.to_owned()));
            told.take()
        };
        let all = tell(true);
        assert_eq!(all.len(), 6);
        assert_eq!(all[..2], ["queues", "while the game stands still they wait"]);
        assert!(all[2].contains("where its threads are") && all[3..5] == ["threads", "driver"] && all[5].ends_with("it hangs"), "{all:?}");
        assert_eq!(tell(false), ["queues", "while the game stands still they wait", "driver", "while the game stands still it hangs"]);
    }

    #[test]
    fn threads_are_told_of_a_few_times_and_not_while_pipelines_are_made() {
        let mut standing = Standing::asked(None);
        assert!(!standing.stacks(3));
        assert_eq!((0..5).filter(|_| standing.stacks(0)).count(), STACKS as usize);
        assert!(["0", " off ", "False", "no"].iter().all(|v| !Standing::asked(Some(v)).stacks(0)));
        assert!(Standing::asked(Some("1")).stacks(0));
    }

    #[test]
    fn the_pools_figures_are_read_where_the_engine_has_them() {
        let source = include_str!("../system/streamed.rs");
        for place in ["USED: usize = 0x98D_26D8;", "BUDGET: usize = 0x9C3_E060;"] {
            assert!(source.contains(&format!("pub const {place}")), "{place}");
        }
    }

    #[test]
    fn the_engine_is_told_that_it_gets_on_only_while_pipelines_are_made() {
        let beats = AtomicU64::new(7);
        assert_eq!((alive(&beats, 0, None), beats.load(Ordering::Relaxed)), (None, 7));
        let since = alive(&beats, 3, None);
        assert_eq!((since.is_some(), beats.load(Ordering::Relaxed)), (true, 8));
        assert_eq!((alive(&beats, 1, since), beats.load(Ordering::Relaxed)), (since, 9));
        assert_eq!((alive(&beats, 0, since), beats.load(Ordering::Relaxed)), (None, 9));
    }
}
