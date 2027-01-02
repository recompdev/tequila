//! What the light goes by, without a game: which arguments of the engine's ours find, which structures its rays take, and when it stands back. On the
//! card: every pipeline (`--ignored`, a driver takes minutes for them the first time).
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::super::plan::Source;
use super::super::testgpu::{Gpu, committed};
use super::places::{Title, bindings, signature};
use super::settings::FIXES;
use super::tracer::told::{self, Event};
use super::tracer::{JOBS, Steps, root};
use super::world::tests::values;
use super::*;

/// Every program finds all it reads, for pictures of each size, on a signature whose one parameter without an entry of the engine's is our memory.
#[test]
fn every_program_beside_the_game_s_finds_its_arguments() {
    if !programs::there() {
        return;
    }
    for level in 0..world::SIZES.len() {
        for (title, names) in JOBS {
            let codes: Vec<_> = names.iter().map(|name| programs::code(name, level).unwrap()).collect();
            let (_, plan, ours) = signature(title, &codes).unwrap_or_else(|why| panic!("{names:?}: {why}"));
            let [stage] = &plan.stages[..] else { panic!("one stage") };
            assert!(stage.root_uavs.is_empty(), "nobody else sets our memory");
            let params = stage.srvs.iter().chain(&stage.uavs).map(|run| run.param).chain(stage.cbvs.iter().map(|c| c.param)).chain(stage.raw_srvs.iter().map(|r| r.param));
            assert!(params.into_iter().all(|p| p != ours), "{names:?}");
            // Two entries of one table never stand at one register.
            let mut places: Vec<_> = stage.uavs.iter().flat_map(|run| run.views.iter().map(|v| (run.param, v.0))).collect();
            let many = places.len();
            places.sort_unstable();
            places.dedup();
            assert_eq!(places.len(), many, "{names:?}");
        }
        for name in ["settings", "cellsAim", "cellsSettle", "lampsDrawn", "guides"] {
            assert!(programs::code(name, level).is_ok_and(|code| code.starts_with(b"DXBC")), "{name}");
        }
        assert!(programs::code("nothing of the kind", level).is_err());
    }
    assert_eq!(Title::ALL.len(), JOBS.len());
}

#[test]
fn restarting_only_writes_the_private_world_buffer() {
    if !programs::there() {
        return;
    }
    for level in 0..world::SIZES.len() {
        let forget = programs::code("forget", level).unwrap();
        let bindings = programs::declared(forget).unwrap();
        assert_eq!(bindings, [programs::Declared { kind: programs::Kind::Written, space: 0, register: 0, shape: 11 }]);
    }
}

/// A program beside the wrong one of the engine's is refused by name, not given what lies at that register there.
#[test]
fn a_program_beside_the_wrong_one_is_refused() {
    if !programs::there() {
        return;
    }
    let code = |name| programs::code(name, 0).unwrap();
    let why = bindings(&Title::TILES, &[code("gbufferFullA")]).err().expect("the lists of tiles have no surfaces");
    assert!(why.contains("has no place") && why.contains(&format!("{:016x}", Title::TILES.hash)), "{why}");
    // What begins off 16 bytes is only read with the word that says by how much.
    let with = bindings(&Title::MATERIALS, &[code("materials")]).unwrap();
    assert!(with.words.iter().any(|w| w.1 == Source::RawShifts) == !with.raw_srvs.is_empty() || with.raw_srvs.is_empty());
}

#[test]
fn each_of_the_game_s_programs_has_one_part() {
    use places::hash;
    let mut all: Vec<u64> = JOBS.iter().map(|b| b.0.hash).chain(hash::OF_PROBES).chain([hash::SUN_LAST]).chain(hash::MIRROR_TRACES).collect();
    let many = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), many);
    assert!(JOBS.iter().all(|b| knows(b.0.hash)) && knows(hash::SUN_LAST));
    // No beside jobs on these hashes. Empty mirror dispatches are checked separately.
    assert!(!hash::OF_PROBES.iter().any(|h| knows(*h)) && !hash::MIRROR_TRACES.iter().any(|h| knows(*h)) && !knows(0));
}

#[test]
fn rays_only_go_through_what_is_built_and_of_now() {
    const STILL: u64 = 0x1000;
    const MOVES: u64 = 0x2000;
    let there = |at: u64| (at == STILL).then_some(7).or((at == MOVES).then_some(8));
    let of = |at, frame| choose(Named { frame: 100, at }, frame, there);
    let both = of([STILL, MOVES], 101).unwrap();
    assert_eq!((both.at, both.instances, both.second), ([STILL, MOVES], [7, 8], true));
    // Without the second, or with the first again, the first stands in for it and is not asked twice.
    for at in [[STILL, 0], [STILL, STILL], [STILL, 0x3000]] {
        let one = of(at, 100).unwrap();
        assert_eq!((one.at, one.instances, one.second), ([STILL; 2], [7; 2], false), "{at:x?}");
    }
    // Nothing near is built, or it is long gone, or nobody named any.
    assert!(of([0, MOVES], 100).is_err_and(|why| why.contains("not built")));
    assert!(of([0x3000, MOVES], 100).is_err_and(|why| why.contains("not built")));
    assert!(of([STILL, MOVES], 100 + BESIDE).is_ok() && of([STILL, MOVES], 101 + BESIDE).is_err_and(|why| why.contains("long gone")));
}

#[test]
fn a_frame_is_ours_only_behind_ray_reconstruction_and_with_room() {
    let here = Here::new();
    let level = 0;
    let begins = |size, frame| here.begins(level, size, frame);
    let quality = [1707, 960];
    assert!(begins(quality, 10).is_err_and(|why| why.contains("Ray Reconstruction")));
    here.pictured(quality, 10, true);
    let first = begins(quality, 11).unwrap();
    assert!(first.anew && first.groups == world::cover(quality));
    here.gathered(11, Ok(()));
    assert!(here.runs(11) && here.runs(12) && here.runs(11 + BESIDE) && !here.runs(12 + BESIDE));
    here.pictured(quality, 11, true);
    assert!(!begins(quality, 12).unwrap().anew);
    here.gathered(12, Ok(()));
    // Another size: what was kept is of the old one.
    here.pictured(quality, 12, true);
    assert!(begins([1280, 720], 13).unwrap().anew);
    // Larger than the memory there is: the game's own light, and nothing of its is left out any more.
    let refused = begins([5120, 2880], 13).err().unwrap();
    assert!(refused.contains("5120 x 2880"), "{refused}");
    here.gathered(13, Err(refused));
    assert!(!here.runs(13));
    // DLSS without it made the last one, or nobody made any for long.
    here.pictured(quality, 14, false);
    assert!(begins(quality, 15).is_err());
    here.pictured(quality, 20, true);
    assert!(begins(quality, 20 + UNSEEN).is_ok() && begins(quality, 21 + UNSEEN).is_err());
    // After a pause what was kept is old.
    here.gathered(28, Ok(()));
    here.pictured(quality, 40, true);
    assert!(begins(quality, 41).unwrap().anew);
}

#[test]
fn split_survives_the_switch_to_native_4k() {
    let here = Here::new();
    let memory = 32187 << 20;
    let quality = [2560, 1440];
    let native = [3840, 2160];
    here.split.store(true, Relaxed);
    here.pictured(quality, 10, true);
    let old = world::room(quality, memory).unwrap();
    here.gathered(11, here.begins(old, quality, 11).map(|_| ()));
    assert!(here.runs(11));

    // The first native gather can precede the DLAA evaluation that reports the new size.
    let first = here.begins(old, native, 12);
    assert!(first.is_err());
    here.gathered(12, first.map(|_| ()));
    here.pictured(native, 12, true);
    let level = world::room(here.picture().unwrap(), memory).unwrap();
    assert_eq!(here.groups(level), [480, 270]);
    let begins = here.begins(level, native, 13).unwrap();
    assert!(begins.anew && begins.groups == [480, 270]);
    here.gathered(13, Ok(()));
    assert!(here.runs(13));
    assert_eq!(here.news(None, false).as_deref(), Some(BOTH));
    let words = settings::words(begins.profile, false, here.split(), FIXES);
    assert_eq!(f32::from_bits(words[settings::at::SPLIT as usize]) * native[0] as f32, 1920.0);
}

/// What water mirrors is made where its rays begin, and put where the engine's last pass over it is: of the same frame, or the one recorded beside it.
#[test]
fn water_is_not_put_where_none_was_made() {
    let here = Here::new();
    assert!(!here.has_water(0) && !here.has_water(1));
    here.water_made(7);
    assert!(here.has_water(7) && here.has_water(8) && !here.has_water(9) && !here.has_water(5));
}

#[test]
fn recording_spans_late_lists_and_rechecks_the_switch_under_the_lock() {
    let slot = RwLock::new(Some(Box::new(1u32)));
    let open = AtomicBool::new(true);
    let first = Recording::acquire(&slot, &open).unwrap();
    std::thread::scope(|scope| {
        let (begun, wait) = std::sync::mpsc::channel();
        let (finish, done) = std::sync::mpsc::channel();
        let (shared, switch) = (&slot, &open);
        let worker = scope.spawn(move || {
            let recording = Recording::acquire(shared, switch).unwrap();
            begun.send(*recording).unwrap();
            done.recv().unwrap();
            // A follow-up list (e.g. NGX after guide preparation) starts here.
            assert_eq!(*recording, 1);
        });
        assert_eq!(wait.recv().unwrap(), 1);
        drop(first);
        assert!(slot.try_write().is_err(), "a second recorder can still start a list");
        finish.send(()).unwrap();
        worker.join().unwrap();
    });
    {
        let mut current = slot.try_write().unwrap();
        open.store(false, Relaxed);
        assert_eq!(current.take().as_deref(), Some(&1));
    }
    assert!(Recording::acquire(&slot, &open).is_none());
    *slot.write().unwrap() = Some(Box::new(2));
    assert!(Recording::acquire(&slot, &open).is_none(), "a warm tracer is not necessarily active");
    open.store(true, Relaxed);
    assert_eq!(*Recording::acquire(&slot, &open).unwrap(), 2);
}

#[test]
fn rapid_toggle_discards_scenes_water_and_history_even_within_one_frame() {
    let here = Here::new();
    let size = [1707, 960];
    here.pictured(size, 10, true);
    here.scenes_said(10, [1, 2]);
    here.gathered(10, Ok(()));
    here.water_made(10);
    assert!(here.has_water(10) && here.replaces_light(10));
    here.reset_world();
    assert!(!here.has_water(10) && !here.replaces_light(10));
    assert!(held(&here.named).is_none());
    assert!(here.begins(0, size, 10).unwrap().anew);
}

/// On, off and on again: what stood before does not count, and the reason is told once and then taken back.
#[test]
fn it_goes_and_comes_back_anew() {
    let here = Here::new();
    let quality = [1707, 960];
    let frame = |n| {
        here.pictured(quality, n, true);
        let begins = here.begins(0, quality, n + 1);
        here.gathered(n + 1, begins.as_ref().map(|_| ()).map_err(Clone::clone));
        begins.unwrap().anew
    };
    assert!(frame(1) && !frame(2));
    // (Off: no reason to tell, and nothing of ours is left out or put anywhere from now on.)
    here.stands_back(String::new());
    assert!(!here.runs(3) && held(&here.why).is_none());
    assert!(frame(3) && !frame(4) && here.runs(5));
    here.stands_back("a reason".into());
    assert_eq!(held(&here.why).as_deref(), Some("a reason"));
    assert!(!here.runs(5) && frame(5) && held(&here.why).is_none());
}

/// Its key is for looking at both in turn, so what it holds stays a while; the menu's Off gives it back at once, as nobody waits for it.
#[test]
fn off_by_the_key_it_can_come_back_at_once() {
    assert_eq!(stays(false, false), Duration::ZERO);
    assert_eq!((stays(false, true), stays(true, false), stays(true, true)), (COMPARES, IDLE, IDLE));
    assert!(COMPARES >= Duration::from_secs(30));
}

/// Turned off, its memory goes only behind the last list that can use it: also one that was begun after it was taken away, by a recorder that had it
/// already, or by NVIDIA's call for the picture.
#[test]
fn what_goes_outlives_every_list_recorded_with_it() {
    let began = Instant::now();
    let at = |ms| began + Duration::from_millis(ms);
    // As `Lists::through` has it: none of the lists under way was begun at that time or before.
    let through = |lists: &[u64]| {
        let lists: Vec<_> = lists.iter().map(|ms| at(*ms)).collect();
        move |since: Instant| lists.iter().all(|begun| *begun > since)
    };
    struct Memory<'a>(&'a AtomicBool);
    impl Drop for Memory<'_> {
        fn drop(&mut self) {
            self.0.store(true, Relaxed);
        }
    }
    let gone = AtomicBool::new(false);
    let recorder = Arc::new(Memory(&gone));
    let mut old = vec![Leaves::new(recorder.clone())];
    let mut turn = |ms, lists: &[u64]| old.retain_mut(|e| !e.may_go(is_shared, at(ms), through(lists)));
    // No list of before is under way, but a recorder has it.
    turn(10, &[]);
    assert!(!gone.load(Relaxed));
    // It begins its list only now, and is done with it: the memory stays until the card is through with that one.
    drop(recorder);
    turn(30, &[20]);
    turn(40, &[20, 35]);
    assert!(!gone.load(Relaxed), "the list of 20 is under way");
    // (Later lists do not have it.)
    turn(50, &[35, 45]);
    assert!(gone.load(Relaxed));
}

/// "VIPT on" is said when its light is on the screen, not when the key goes down; and if it does not come the player hears why.
#[test]
fn the_player_hears_what_came_of_the_key() {
    let here = Here::new();
    let nothing = String::new();
    assert_eq!((here.news(None, false), here.news(Some(&nothing), false)), (None, None));
    let missing = "it needs Ray Reconstruction: turn it on".to_owned();
    assert_eq!(here.news(Some(&missing), false).unwrap(), format!("VIPT: {missing}"));
    assert!(here.news(None, true).is_some_and(|text| text.contains("refused")));
    here.gathered(2, Ok(()));
    assert_eq!(here.news(None, false).as_deref(), Some(WHOLE));
    here.split.store(true, Relaxed);
    assert_eq!(here.news(None, false).as_deref(), Some(BOTH));
    here.stands_back(String::new());
    assert_eq!(here.news(None, false), None);
}

/// Side by side the engine's probes and mirrors are made as ever: its half of the picture needs them.
#[test]
fn beside_the_game_s_own_light_nothing_is_left_out() {
    let here = Here::new();
    here.pictured([1707, 960], 1, true);
    here.gathered(2, here.begins(0, [1707, 960], 2).map(|_| ()));
    assert!(here.runs(2) && here.replaces_light(2));
    here.split.store(true, Relaxed);
    assert!(here.runs(2) && !here.replaces_light(2));
}

/// The game's own clock runs two seconds of ours for each of its minutes and goes over midnight: what is kept stays. A jump lets go of it, until the sky has followed.
#[test]
fn light_of_another_hour_is_let_go() {
    let here = Here::new();
    let quality = [1707, 960];
    here.pictured(quality, 1, true);
    let anew = |n| {
        let begins = here.begins(0, quality, n);
        here.gathered(n, begins.as_ref().map(|_| ()).map_err(Clone::clone));
        begins.unwrap().anew
    };
    assert!(anew(1));
    for (n, (h, m)) in [(2, (23, 58)), (3, (23, 59)), (4, (0, 3)), (5, (0, 4))] {
        here.clock(h, m);
        assert!(!anew(n), "{h}:{m}");
    }
    here.clock(12, 0);
    assert!(anew(6) && !anew(7));
    // (Back in time, too. The sky takes seconds to follow: then it goes again, and at last no more.)
    here.clock(9, 0);
    let at = held(&here.jumped).as_ref().unwrap().at;
    let after = |ms| here.hour_is_new(at + Duration::from_millis(ms));
    assert!(after(0) && !after(100) && after(1600) && !after(3900) && after(15000) && !after(15001) && after(30000));
    assert!(!after(60000) && held(&here.jumped).is_none());
    // Off when the time changed, and on ten seconds later: at once, and then for what is left of them. On after a minute: once.
    for (hour, on, left) in [(20, 10_000, [14_100, 22_100]), (4, 60_000, [0; 2])] {
        here.clock(hour, 0);
        let at = held(&here.jumped).as_ref().unwrap().at;
        let after = |ms| here.hour_is_new(at + Duration::from_millis(ms));
        assert!(after(on) && !after(on + 100));
        assert!(left == [0; 2] || left.iter().all(|&ms| after(ms) && !after(ms + 100)));
        assert!(!after(90_000) && held(&here.jumped).is_none());
    }
}

/// Passes beside the gather go by its size once that stands, and by the most there can be before.
#[test]
fn other_lists_wait_until_the_size_stands() {
    let here = Here::new();
    let quality = [1707, 960];
    here.pictured(quality, 0, true);
    for frame in 0..STANDS {
        assert_eq!(here.groups(0), world::most(0, held(&here.last).size), "frame {frame}");
        here.begins(0, quality, 1).unwrap();
    }
    assert_eq!(here.groups(0), world::cover(quality));
    // (The picture is of another size already.)
    here.pictured([1280, 720], 0, true);
    assert_ne!(here.groups(0), world::cover(quality));
}

/// Off, nothing is held and no recorder looks.
#[test]
fn off_it_is_nothing() {
    assert!(!settings::on() && !open() && !HERE.any.load(Relaxed) && !ready());
    assert_eq!((status(), line()), ("Off".into(), String::new()));
}

#[test]
#[ignore = "a driver takes minutes for these programs the first time"]
fn every_pipeline_can_be_made() {
    let Some(gpu) = Gpu::get() else { return };
    if !programs::there() {
        return;
    }
    let level = std::env::var("TEQUILA_VIPT_LEVEL").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let began = Instant::now();
    let tracer = Tracer::make(&gpu.device, level, &|| false).unwrap();
    println!("made after {} ms", began.elapsed().as_millis());
    assert!(tracer.drawn.is_some() && tracer.world_at() != 0);
    assert!(JOBS.iter().all(|(title, names)| tracer.beside(title.hash).unwrap().runs(&names.iter().map(|n| (*n, [1; 3])).collect::<Vec<_>>()).count() == names.len()));
    // Given up while it is made, it is an error and not half of it.
    assert!(Tracer::make(&gpu.device, level, &|| true).is_err());
    // Turned off while it waits for room, it takes none.
    assert!(world::made(&gpu.device, 1 << 20, &|| true).is_err() && world::made(&gpu.device, 1 << 20, &|| false).is_ok());
    // With `TEQUILA_D3D_DEBUG=1` Direct3D's debug layer looked on.
    println!("the debug layer listens: {}", gpu.device.cast::<ID3D12InfoQueue>().is_ok());
    let said = gpu.complaints();
    assert!(said.is_empty(), "{said:#?}");
}

/// Every entry ours read or write beside a program of the engine's is one it reads or writes too, or lies in the table all of them share. And both
/// near scenes are where [`super::record`] asks for them.
#[test]
#[ignore = "needs the pack of the game's programs"]
fn the_game_s_programs_have_those_entries_themselves() {
    use super::super::desc::Stage;
    use super::super::pack;
    let pack = pack::Pack::open(&pack::tests::real()).unwrap();
    // What only the frame's own table has, which is the same for all of these: the scale of light for the surface of water, which the program that
    // begins its rays does not read, the map of where waves throw light, whose number is taken down where the materials' are, and the constants of
    // the view, of which glass, rays of screen space from water and raw mirrors have no need themselves.
    const SHARED: [(u64, u8, u32); 6] = [
        (places::hash::WATER_RAYS[0], 0, 22),
        (places::hash::WATER_RAYS[1], 0, 22),
        (places::hash::MATERIALS, 0, 93),
        (places::hash::PANES, 0, 129),
        (places::hash::WATER_RAYS[1], 0, 129),
        (places::hash::GLEAM_RAW, 0, 129),
    ];
    let mut missing = Vec::new();
    for title in Title::ALL {
        let program = pack.program(title.hash, Stage::Compute).unwrap_or_else(|why| panic!("{:016x}: {why}", title.hash));
        let b = &program.bindings;
        let mut has: Vec<(u8, u32)> = b.cbvs.iter().map(|c| (c.slot, c.entry)).chain(b.raw_srvs.iter().map(|r| (r.slot, r.entry))).collect();
        has.extend(b.srvs.iter().chain(&b.uavs).map(|v| (v.1.slot, v.1.entry)).chain(b.slot_entries.iter().copied()));
        let of = |(slot, entry)| (title.hash, slot, entry);
        missing.extend(title.entries().filter(|e| !has.contains(e)).map(of).filter(|m| !SHARED.contains(m)).map(|(h, slot, entry)| format!("{h:016x} {slot}:{entry}")));
    }
    assert!(missing.is_empty(), "{missing:?}");
    let rays = pack.program(places::hash::PROBE_TRACE, Stage::Compute).unwrap();
    let scenes: Vec<_> = rays.bindings.structures.iter().map(|s| (s.slot, s.entry)).collect();
    assert_eq!(scenes[..2], [(1, 1), (1, 3)]);
    for left_out in places::hash::OF_PROBES.iter().chain(&places::hash::MIRROR_TRACES) {
        assert!(pack.has(*left_out, Stage::Compute), "{left_out:016x}");
    }
}

// ---- What may run beside what ---------------------------------------------------------------------------------------------------------------------------

/// What the passes that do not wait for the one before them read and write (and those they stand between), by the parts of `shared.hlsli`, as their sources
/// have it. "view" is all that `header` reads and the gather alone writes: the count of frames, the camera, where the tables of the materials are.
/// "orders": the counts of groups. What only the log reads is left out, where it is added to atomically.
const TOUCHED: &[(&str, &str, &str)] = &[
    // Name, read, written.
    ("settings", "view sun lamps clouds", "level change slots cells_head rays_head passes"),
    ("farKeep", "view level surfaces", "lots pens"),
    ("farAge", "view level surfaces sun lamps", "far"),
    ("farAdd", "view sun far taken", "lots pens lamps slots"),
    ("ready", "view level sun lamps", "ready lot_tick"),
    ("hints", "view level change", "hints"),
    ("grid", "view level sun lamps ready", "grid"),
    ("cellsFind", "view keys asked lit", "cells_head todo"),
    ("cellsAim", "view level cells_head todo places lit hints", "rays_head rays firsts"),
    ("cellsSettle", "view level change sun clouds lamps ready grid pens keys cells_head todo firsts hints rays found", "lit lots"),
    ("tallyNone", "", "rays_head"),
    ("fog", "view level sun clouds lamps ready grid pens hints sky surfaces beams", "haze keys asked places lit lots"),
    ("mix", "view level sun lamps ready slots surfaces beams stuff held ends glass leaves", "light glow thru paths chosen seen rises evens measured leaves"),
    ("glassFind", "view level glass_head panes", "glass_count glass_list glass"),
    ("glassTally", "glass_count", "orders"),
    ("waterFind", "view level water_head", "water_count glass_list glass water"),
    ("waterTally", "water_count", "orders"),
    // Beside the engine's.
    ("gbufferFullA", "view passes", "surfaces woods"),
    ("gbufferFullB", "view passes", "surfaces woods"),
    ("lampsSame", "sun taken", "lamps"),
    ("begin", "", "view taken passes"),
    ("paintA", "view leaves", "surfaces leaves"),
    ("paintB", "view leaves", "surfaces leaves"),
    ("lampsBegin", "", "mask lamps known"),
    ("lampsMask", "", "mask"),
    ("lampsCopy", "view level mask", "lamps known sun cloud_rows change"),
    ("sky", "view", "sky sky_tick"),
    ("clouds", "", "clouds"),
    ("skyFine", "", "sky_fine"),
    ("farLamps", "view sun taken known", "far"),
    ("fogLight", "view level haze", "its_air"),
    ("putLight", "view level passes surfaces light woods leaves", "thru glow paths held leaves its_light"),
    ("putWaves", "view level surfaces sun shore tables", "its_waves"),
    ("waterBegin", "view sun", "water_head water_count"),
    ("waterInputs", "water_head", "water"),
    ("lampsNone", "", "taken"),
    ("lampsKnown", "passes lamps sun", "taken"),
    ("lampsTaken", "passes level view fits", "taken its_lists"),
];

fn touched(name: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    let &(_, read, written) = TOUCHED.iter().find(|t| t.0 == name).unwrap_or_else(|| panic!("{name} does not wait, and nobody says what it touches"));
    (read.split_whitespace().collect(), written.split_whitespace().collect())
}

/// What one of them writes and the other reads or writes too.
fn shared(a: &str, b: &str) -> Vec<&'static str> {
    let ((reads_a, writes_a), (reads_b, writes_b)) = (touched(a), touched(b));
    let mut all: Vec<_> = writes_a.iter().filter(|w| reads_b.contains(w) || writes_b.contains(w)).copied().collect();
    all.extend(writes_b.iter().filter(|w| reads_a.contains(w)));
    all
}

#[test]
fn programs_beside_the_game_s_wait_for_what_they_share() {
    let mut beside = 0;
    for (_, names) in JOBS {
        // (Of the glass, one is put before the engine's program and one behind it: they never follow each other.)
        let names = if names.contains(&"glassPut") { &names[..1] } else { names };
        let mut since = vec![names[0]];
        for name in &names[1..] {
            if !tracer::beside_the_last(name) {
                since.clear();
            }
            for other in &since {
                let both = shared(other, name);
                assert!(both.is_empty(), "{other} and {name} share {both:?}");
                beside += 1;
            }
            since.push(name);
        }
    }
    assert_eq!(beside, 2 + 6 + 2, "two gathers, the lights, the haze, the picture's light");
    // (It finds what is there: each of these needs the one before.)
    for (a, b) in [("lampsBegin", "lampsMask"), ("lampsMask", "lampsCopy"), ("lampsSame", "begin"), ("begin", "paintA"), ("waterBegin", "waterInputs"), ("lampsKnown", "lampsTaken")] {
        assert!(!shared(a, b).is_empty() && !tracer::beside_the_last(b), "{a}, {b}");
    }
}

/// Passes that run side by side, together.
fn stretches(told: &[Event]) -> Vec<Vec<&'static str>> {
    let name = |e: &Event| if let Event::Pass(name) = e { Some(*name) } else { None };
    told.split(|e| *e == Event::Wait).map(|part| part.iter().filter_map(name).collect::<Vec<_>>()).filter(|part| !part.is_empty()).collect()
}

/// Each pass by its name and how often it came before, and in which stretch it is.
fn numbered(parts: &[Vec<&'static str>]) -> Vec<((&'static str, usize), usize)> {
    let mut all: Vec<((&'static str, usize), usize)> = Vec::new();
    for (at, part) in parts.iter().enumerate() {
        for name in part {
            let before = all.iter().filter(|a| a.0.0 == *name).count();
            all.push(((name, before), at));
        }
    }
    all
}

/// The steps as they are put into a list: the same passes as often as one after the other, each behind all that it needs, and no wait behind another.
#[test]
fn steps_wait_for_what_they_share_and_for_nothing_twice() {
    let Some(gpu) = Gpu::get().filter(|_| programs::there()) else { return };
    let tracer = Tracer::of_some(&gpu.device, 0, &[], 1 << 20).unwrap();
    let heap = heap(&gpu.device);
    let [whole, both] = [false, true].map(|split| settings::words(&PROFILES[1], false, split, FIXES));
    let paths = if settings::overlap() { 38 } else { 39 };
    for (what, before, now) in [("paths", 43, paths), ("split", 43, paths), ("glass", 9, 7), ("water", 9, 7), ("sun", 2, 2)] {
        let told = [false, true].map(|fast| {
            // SAFETY: a list that is closed and never run.
            unsafe {
                let allocator: ID3D12CommandAllocator = gpu.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list: ID3D12GraphicsCommandList7 = gpu.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                list.SetDescriptorHeaps(&[Some(heap.clone())]);
                list.SetComputeRootSignature(&tracer.signature);
                let mut mark = |_| {};
                let mut steps = Steps::new(&tracer, &list, fast, &mut mark);
                match what {
                    "paths" => steps.paths(&whole, [160, 90], false),
                    "split" => steps.paths(&both, [160, 90], false),
                    "sun" => steps.sun([160, 90], true),
                    _ => steps.panes(what == "water", [160, 90]),
                }
                list.Close().unwrap();
            }
            told::taken()
        });
        // No wait first, last, or behind another: those around the steps are not theirs.
        assert!(told[1].first() != Some(&Event::Wait) && told[1].last() != Some(&Event::Wait) && !told[1].windows(2).any(|w| w == [Event::Wait; 2]), "{what}");
        let [turns, fast] = told.each_ref().map(|t| stretches(t));
        assert_eq!((turns.len(), fast.len()), (before, now), "{what}");
        let (turns, fast) = (numbered(&turns), numbered(&fast));
        assert_eq!(turns.len(), fast.len(), "{what}");
        let place = |pass| fast.iter().find(|f| f.0 == pass).unwrap_or_else(|| panic!("{what}: {pass:?} is missing")).1;
        for (i, &(first, _)) in turns.iter().enumerate() {
            for &(then, _) in &turns[i + 1..] {
                if place(first) >= place(then) {
                    let both = shared(first.0, then.0);
                    assert!(both.is_empty(), "{what}: {then:?} does not wait for {first:?}: {both:?}");
                }
            }
        }
    }
    let said = gpu.complaints();
    assert!(said.is_empty(), "{said:#?}");
}

// ---- The same on the card -------------------------------------------------------------------------------------------------------------------------------

/// Views for programs that index them. (None does without a surface that a ray meets.)
fn heap(device: &ID3D12Device) -> ID3D12DescriptorHeap {
    let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 1_000_000, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 };
    // SAFETY: a plain creation.
    unsafe { device.CreateDescriptorHeap(&desc) }.unwrap()
}

/// A number that `shared.hlsli` defines, for the smallest pictures.
fn off(name: &str) -> usize {
    values::of(include_str!("../../../shaders/vipt/shared.hlsli"), "", name) as usize
}

const TICK: u32 = 10;
const PLACE: [f32; 3] = [100.0, 200.0, 30.0];

/// Memory of ours as it might be in the middle of a game: a floor and a wall, lamps near, far off and drawn one by one, cells of the light cache, hints,
/// glass and water before the picture. All rays go to the sky: there is no structure with anything in it.
struct Scene {
    bytes: Vec<u8>,
    seed: u32,
}

impl Scene {
    fn put(&mut self, at: usize, words: &[u32]) {
        for (to, word) in self.bytes[at..].as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *to = word.to_le_bytes();
        }
    }
    fn reals(&mut self, at: usize, reals: &[f32]) {
        for (to, real) in self.bytes[at..].as_chunks_mut::<4>().0.iter_mut().zip(reals) {
            *to = real.to_le_bytes();
        }
    }
    fn any(&mut self) -> u32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed
    }
    fn between(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * (self.any() >> 8) as f32 / 16_777_216.0
    }
    /// 96 bytes of a lamp, the 32 of its beam and the 256 of its planes.
    fn lamp(&mut self, [to, beam, clip]: [usize; 3], [x, y, z]: [f32; 3], number: u32) {
        let [r, g, b] = [0; 3].map(|_| self.between(5.0, 60.0));
        self.reals(to, &[x, y, z, 1.0 / 900.0, r, g, b]);
        self.reals(to + 32, &[0.0, 0.0, -1.0, 0.01]);
        self.put(to + 64, &[half(0.1) | half(0.1) << 16, 0, number, number << 4]);
        self.reals(to + 80, &[1.0, 0.0, 0.0, g * 0.01]);
        self.put(beam + 24, &[half(0.1), 255]);
        self.put(clip, &[half(1.0) << 16, 1f32.to_bits(), half(0.1)]);
    }

    fn new([w, h]: [u32; 2]) -> Scene {
        let mut s = Scene { bytes: vec![0; world::size_for(world::SIZES[0]) as usize], seed: 0x1234_5678 };
        let pixels = world::SIZES[0] as usize;
        s.put(0, &[TICK, off("MAGIC") as u32]);
        s.put(16, &[w, h]);
        s.reals(28, &[1.0]);
        s.reals(48, &[0.3, 0.4, 0.866]);
        s.put(60, &[1]);
        s.reals(64, &[5.0, 4.5, 4.0]);
        s.reals(80, &PLACE);
        s.put(92, &[TICK]);
        s.reals(104, &[1.0]);
        s.reals(116, &[20000.0, 1.0, 0.5]);
        s.put(704, &[100 * 256 * 23, 100]);
        for side in 0..2 {
            let a = off("OFF_CAM") + side * 96;
            s.reals(a, &[0.9, 0.0, 0.0, 1.0, 0.0, 0.0, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0]);
            s.reals(a + 48, &PLACE);
        }
        for (name, many) in [("OFF_SKY", 32 * 32), ("OFF_FINE", 256 * 256)] {
            for i in 0..many {
                let b = s.between(0.5, 1.5);
                s.put(off(name) + i * 8, &[half(b * 0.5) | half(b * 0.7) << 16, half(b)]);
            }
        }
        // What the picture shows: a floor, a wall across behind it, sky above.
        let surfaces = off("OFF_FG");
        for y in 0..h {
            let down = (y as f32 + 0.5) / h as f32 * 2.0 - 1.0;
            for x in 0..w {
                let (z, n) = match down {
                    ..-0.7 => (0.0, 0),
                    ..0.1 => (30.0 + (x / 64) as f32, normal([0.0, -1.0, 0.0])),
                    _ => ((1.6 / (0.5 * down)).min(30.0), normal([0.0, 0.0, 1.0])),
                };
                s.put(surfaces + (y * w + x) as usize * 16, &[z.to_bits(), n, 40 + (x / 32 & 63), 0xff_ffff]);
            }
        }
        // Lamps near, and some that the rays of the engine do not know.
        const NEAR: u32 = 80;
        s.put(76, &[NEAR]);
        s.put(off("OFF_FAR") + 4, &[NEAR, 1f32.to_bits(), TICK]);
        for i in 0..NEAR as usize {
            let place = [s.between(-40.0, 40.0), s.between(-5.0, 60.0), s.between(-1.0, 8.0)];
            s.lamp([off("OFF_LAMP") + i * 96, off("OFF_BEAM") + i * 32, off("OFF_CLIP") + i * 256], place, i as u32);
        }
        for i in (0..512).step_by(2) {
            let (head, body) = (off("OFF_FAR_HEAD") + i * 32, off("OFF_FAR_BODY") + i * 384);
            let [x, y, z] = [s.between(-200.0, 200.0), s.between(20.0, 300.0), s.between(0.0, 20.0)];
            s.lamp([body, body + 96, body + 128], [x, y, z], 248 + i as u32);
            let (ago, key) = (s.any() % 3, s.any() | 1);
            s.put(head, &[key, TICK - ago, 20, 0]);
            s.reals(head + 16, &[x + PLACE[0], y + PLACE[1], z + PLACE[2]]);
            s.put(head + 28, &[i as u32 + 1]);
        }
        // Lamps that were drawn in the last frame. (They lie apart, so that each finds room in its cube.)
        const DRAWN: usize = 3000;
        let lots = off("OFF_LOT");
        let first = lots + 64 + 2 * off("PENS") * off("PEN_SIZE");
        s.put(lots, &[TICK - 1, DRAWN as u32, 0]);
        for i in 0..DRAWN {
            let (row, line) = ((i % 60) as f32, (i / 60) as f32);
            let at = first + i * off("LOT_SIZE");
            s.reals(at, &[PLACE[0] + 24.0 * (row - 30.0), PLACE[1] + 80.0 + 24.0 * line, PLACE[2] + 3.0, 0.01, 1e6, 1e6, 1e6]);
            s.reals(at + 32, &[0.0, 0.0, -1.0, 1.0]);
            s.put(at + 56, &[i as u32 % 8, 0]);
        }
        // The light cache, and the hints.
        s.put(off("OFF_CACHE") + 4, &[200_000]);
        let [keys, asked, places, lit] = ["OFF_KEY", "OFF_ASKED", "OFF_PLACE", "OFF_LIT"].map(off);
        for i in 0..world::CELLS as usize {
            if s.any() & 16 == 0 {
                continue;
            }
            let (key, ago) = (s.any() | 1, s.any() % 4);
            s.put(keys + i * 4, &[key]);
            s.put(asked + i * 4, &[TICK - ago]);
            let [x, y, z] = [s.between(-30.0, 30.0), s.between(0.0, 60.0), s.between(-2.0, 10.0)];
            s.reals(places + i * 16, &[x + PLACE[0], y + PLACE[1], z + PLACE[2]]);
            s.put(places + i * 16 + 12, &[normal([0.0, 0.0, 1.0])]);
            let (light, sure) = (s.between(0.1, 2.0), s.between(0.0, 7.0));
            s.reals(lit + i * 32, &[light; 7]);
            s.put(lit + i * 32 + 12, &[half(sure) | (TICK - ago) << 16]);
        }
        let [hints, ways, news] = ["OFF_HINT", "OFF_HINT_WAY", "OFF_HINT_NEW"].map(off);
        for i in 0..world::HINTS as usize {
            let (key, ago) = (s.any() | 1, s.any() % 3);
            s.put(hints + i * 16, &[key, TICK - ago, (key >> 8 & 3) << 29 | half(60.0), 0x8000_0010]);
            for way in 0..64 {
                let (worth, mean, sum, count) = (s.between(0.0, 1.0), s.between(0.0, 1.0), s.any() >> 20, s.any() >> 29);
                s.put(ways + i * 512 + way * 8, &[worth.to_bits(), half(mean) | half(20.0) << 16]);
                s.put(news + i * 512 + way * 8, &[sum, count]);
            }
        }
        // Glass and water over parts of the picture, six metres off.
        let (glass, water) = (off("OFF_GLASS"), off("OFF_WATER"));
        for g in [glass, water] {
            s.put(g, &[TICK]);
            s.put(g + 16, &[w, h]);
            for a in [32, 96] {
                s.reals(g + a, &[0.9, 0.0, 0.0, 1.0, 0.0, 0.0, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0, PLACE[0], PLACE[1], PLACE[2], 0.0]);
            }
            s.reals(g + 160, &[0.1]);
            s.put(g + 204, &[1]);
        }
        for i in (0..(w * h) as usize).filter(|i| i / 48 % 3 == 0) {
            let seen = [2048 | 2 << 24, (1.0f32 - 0.1 / 6.0).to_bits()];
            s.put(glass + 256 + pixels * 4 + i * 8, &seen);
            s.put(water + 256 + i * 8, &seen);
        }
        s
    }
}

/// As `packNormal` has it.
fn normal(n: [f32; 3]) -> u32 {
    let sum = n[0].abs() + n[1].abs() + n[2].abs();
    let [x, y, z] = n.map(|v| v / sum);
    let e = if z < 0.0 { [(1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y)] } else { [x, y] };
    let [x, y] = e.map(|v| ((v * 0.5 + 0.5).clamp(0.0, 1.0) * 65535.0).round() as u32);
    x | y << 16
}

/// A number of 16 bits, near enough, for what is neither tiny nor huge.
fn half(v: f32) -> u32 {
    if v < 1e-4 { 0 } else { (v.to_bits() >> 13) - (112 << 10) }
}

/// A card with the memory of ours on it, as [`Scene`] has it.
struct Stage {
    gpu: Gpu,
    tracer: Tracer,
    /// As it was at first, and as [`Stage::reach`] left it.
    first: ID3D12Resource,
    then: ID3D12Resource,
    heap: ID3D12DescriptorHeap,
    /// A structure without anything in it.
    nothing: ID3D12Resource,
    /// For what is bound and not read; its second half for counts of groups.
    plain: ID3D12Resource,
    groups: [u32; 2],
}

const COUNTS_AT: u64 = 32768;

impl Stage {
    fn new(gpu: Gpu, tracer: Tracer, size: [u32; 2]) -> Stage {
        let made = |bytes| committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let scene = Scene::new(size);
        let first = made(scene.bytes.len() as u64);
        gpu.write_buffer(&first, 0, &scene.bytes);
        let inputs = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
            Type: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL,
            DescsLayout: D3D12_ELEMENTS_LAYOUT_ARRAY,
            ..Default::default()
        };
        let mut needs = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
        let near = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut nothing: Option<ID3D12Resource> = None;
        // SAFETY: a build without instances into memory as large as it asks for, which lives until it has run.
        unsafe {
            gpu.device.cast::<ID3D12Device5>().unwrap().GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut needs);
            let desc = D3D12_RESOURCE_DESC { Width: needs.ResultDataMaxSizeInBytes, ..first.GetDesc() };
            let state = D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE;
            gpu.device.CreateCommittedResource(&near, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut nothing).unwrap();
            let notes = made(needs.ScratchDataSizeInBytes.max(256));
            let build = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
                DestAccelerationStructureData: nothing.as_ref().unwrap().GetGPUVirtualAddress(),
                Inputs: inputs,
                ScratchAccelerationStructureData: notes.GetGPUVirtualAddress(),
                ..Default::default()
            };
            gpu.run(|list| list.BuildRaytracingAccelerationStructure(&build, None));
        }
        Stage { heap: heap(&gpu.device), nothing: nothing.unwrap(), plain: made(2 * COUNTS_AT), then: made(scene.bytes.len() as u64), first, tracer, groups: world::cover(size), gpu }
    }

    /// The arguments of our programs, as the recorder sets them. `counts`: where those that count groups write.
    unsafe fn bind(&self, list: &ID3D12GraphicsCommandList7, words: &[u32; 16]) {
        // SAFETY: memory that lives until the list has run.
        unsafe {
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.tracer.signature);
            list.SetComputeRoot32BitConstants(root::WORDS, 16, words.as_ptr().cast(), 0);
            let plain = self.plain.GetGPUVirtualAddress();
            list.SetComputeRootUnorderedAccessView(root::WORLD, self.tracer.world_at());
            list.SetComputeRootUnorderedAccessView(root::ORDERS, plain + COUNTS_AT);
            list.SetComputeRootUnorderedAccessView(root::POOL, plain);
            list.SetComputeRootShaderResourceView(root::SHIFTS, plain);
            for i in 0..2 {
                list.SetComputeRootShaderResourceView(root::SCENES[i], self.nothing.GetGPUVirtualAddress());
                list.SetComputeRootUnorderedAccessView(root::INSTANCES[i], plain);
            }
        }
    }

    /// The memory as it was at first.
    unsafe fn begin_anew(&self, list: &ID3D12GraphicsCommandList7) {
        // SAFETY: both of that many bytes.
        unsafe { list.CopyBufferRegion(self.tracer.buffer(), 0, &self.first, 0, self.first.GetDesc().Width) };
        tracer::all_is_seen(list);
    }

    fn groups_of(&self, name: &str) -> [u32; 3] {
        let [w, h] = self.groups;
        match name {
            "farKeep" => [512, 1, 1],
            "farAge" | "farAdd" => [8, 1, 1],
            "grid" => [6, 72, 1],
            "hints" => [256, 64, 1],
            "cellsFind" => [8192, 1, 1],
            "cellsAim" | "cellsSettle" => [64, 32, 1],
            "glassFind" | "waterFind" => [w, h, 1],
            _ => [1; 3],
        }
    }

    /// These, each behind a wait.
    unsafe fn in_turn(&self, list: &ID3D12GraphicsCommandList7, words: &[u32; 16], names: &[&str]) {
        // SAFETY: the caller's list.
        unsafe {
            self.bind(list, words);
            for name in names {
                let [x, y, z] = self.groups_of(name);
                list.SetPipelineState(self.tracer.own.named(name));
                list.Dispatch(x, y, z);
                tracer::all_is_seen(list);
            }
        }
    }

    /// Keeps the memory as it is after these. (Lists that waves put their own into come out in another order each time, and what comes next goes by it: so
    /// all that is compared begins with the same one.)
    fn reach(&self, words: &[u32; 16], names: &[&str]) {
        // SAFETY: a list of our own that is run to its end.
        self.gpu.run(|list| unsafe {
            self.begin_anew(list);
            self.in_turn(list, words, names);
        });
        // (In a list of its own: in the other it was copied into, and Direct3D's debug layer wants a buffer to be one or the other.)
        // SAFETY: as above.
        self.gpu.run(|list| unsafe { list.CopyBufferRegion(&self.then, 0, self.tracer.buffer(), 0, self.first.GetDesc().Width) });
    }

    /// The memory after these, from where [`Self::reach`] left it, and the counts of groups they wrote.
    fn after(&self, words: &[u32; 16], names: &[&str]) -> Vec<u8> {
        // SAFETY: as above.
        self.gpu.run(|list| unsafe {
            list.CopyBufferRegion(self.tracer.buffer(), 0, &self.then, 0, self.first.GetDesc().Width);
            tracer::all_is_seen(list);
            self.in_turn(list, words, names);
        });
        let mut all = self.memory();
        all.extend(self.gpu.read_buffer(&self.plain, COUNTS_AT, 32));
        all
    }

    fn memory(&self) -> Vec<u8> {
        // SAFETY: a live buffer.
        let mut all = self.gpu.read_buffer(self.tracer.buffer(), 0, unsafe { self.first.GetDesc() }.Width);
        in_order(&mut all);
        all
    }
}

fn word(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize
}

/// Lists that waves put their own into, each where there is room, are brought into an order that does not go by who came first.
fn in_order(bytes: &mut [u8]) {
    fn sort<const N: usize>(bytes: &mut [u8], at: usize, many: usize) {
        bytes[at..at + many * N].as_chunks_mut::<N>().0.sort_unstable();
    }
    let (pixels, lit) = (world::SIZES[0] as usize, world::CELLS_LIT as usize);
    sort::<4>(bytes, off("OFF_TODO"), word(bytes, off("OFF_CACHE")).min(lit));
    sort::<8>(bytes, off("OFF_RAYS") + 64, word(bytes, off("OFF_RAYS")).min(2 * pixels));
    // (Where the rays of each cell begin in that row: "OFF_FIRST" of `stages.hlsl`.)
    let firsts = off("OFF_GLOW") + pixels * 4 + lit * 4 * 4 + lit * 16;
    bytes[firsts..firsts + lit * 4].fill(0);
    let (glass, water) = (off("OFF_GLASS"), off("OFF_WATER"));
    let seen = word(bytes, glass + 176).max(word(bytes, water + 176)).min(pixels);
    let waits = word(bytes, water + 180).min(pixels - seen);
    sort::<4>(bytes, glass + 256, seen);
    sort::<4>(bytes, glass + 256 + (pixels - waits) * 4, waits);
    // The lamps that are kept though nobody drew them. By which number each cube of the world knows them is left out.
    let (lots, pens) = (off("OFF_LOT"), off("PENS"));
    for side in 0..2 {
        let many = word(bytes, lots + 4 + side * 4).min(off("LOTS"));
        sort::<80>(bytes, lots + 64 + 2 * pens * 256 + side * off("LOTS") * 80, many);
        let at = lots + 64 + side * pens * 256;
        bytes[at..at + pens * 256].as_chunks_mut::<256>().0.iter_mut().for_each(|pen| pen[8..].fill(0));
        sort::<256>(bytes, at, pens);
    }
}

/// How many words differ.
fn differ(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0).filter(|(a, b)| a != b).count()
}

/// What runs side by side leaves the same memory whichever of them is first, to the bit: neither reads or overwrites what the other wrote. And the test
/// sees it where that is not so.
#[test]
fn passes_side_by_side_have_nothing_to_do_with_each_other() {
    let Some(gpu) = Gpu::get().filter(|_| programs::there()) else { return };
    let names = ["settings", "farKeep", "farAge", "farAdd", "ready", "hints", "grid", "cellsFind", "cellsAim", "cellsSettle", "tallyNone", "glassFind", "glassTally", "waterFind", "waterTally"];
    let tracer = Tracer::of_some(&gpu.device, 0, &names, world::size_for(world::SIZES[0])).unwrap();
    let stage = Stage::new(gpu, tracer, [1280, 720]);
    let paths = settings::words(&PROFILES[1], false, false, FIXES);
    let [glass, water] = [false, true].map(|water| settings::pane_words(&PROFILES[1], false, false, water, FIXES));
    let head: &[&str] = &["settings", "farKeep", "farAge", "farAdd", "ready"];
    let found = [head, &["hints", "cellsFind"]].concat();
    let aimed = [&found[..], &["grid", "cellsAim"]].concat();
    let pairs: [(&[u32; 16], &[&str], [&str; 2]); 9] = [
        (&paths, &head[..1], ["farKeep", "farAge"]),
        (&paths, &head[..1], ["farKeep", "cellsFind"]),
        (&paths, &head[..2], ["farAge", "hints"]),
        (&paths, &found, ["grid", "cellsAim"]),
        (&paths, &aimed, ["cellsSettle", "tallyNone"]),
        (&glass, &[], ["farKeep", "glassFind"]),
        (&glass, &["farKeep", "glassFind"], ["glassTally", "farAge"]),
        (&water, &[], ["farKeep", "waterFind"]),
        (&water, &["farKeep", "waterFind"], ["waterTally", "farAge"]),
    ];
    for (words, before, [a, b]) in pairs {
        stage.reach(words, before);
        let of = |names: &[&str]| stage.after(words, names);
        let (none, one, other) = (of(&[]), of(&[a]), of(&[b]));
        let many = [differ(&none, &one), differ(&none, &other)];
        println!("{a} writes {} words, {b} {}", many[0], many[1]);
        assert!(!many.contains(&0), "{a} and {b}: one of them does nothing here");
        let both = of(&[a, b]);
        assert_eq!(differ(&both, &of(&[a, b])), 0, "{a} and {b} by themselves");
        assert_eq!(differ(&both, &of(&[b, a])), 0, "{a} and {b}");
    }
    // These do not go side by side, and it shows.
    for (before, a, b) in [(&head[..2], "farAge", "farAdd"), (&head[..3], "farAdd", "ready"), (&head[..5], "hints", "settings"), (&head[..0], "settings", "cellsFind")] {
        stage.reach(&paths, before);
        let of = |names: [&str; 2]| stage.after(&paths, &names);
        assert!(differ(&of([a, b]), &of([b, a])) > 0, "{a} and {b}");
    }
    let said = stage.gpu.complaints();
    assert!(said.is_empty(), "{said:#?}");
}

#[derive(Clone, Copy, Debug)]
enum What {
    Paths,
    Glass,
    Water,
}

impl Stage {
    /// One of the three rows of passes, as the recorder puts it into a list.
    unsafe fn steps(&self, list: &ID3D12GraphicsCommandList7, what: What, profile: usize, fast: bool) {
        let p = &PROFILES[profile];
        let words = match what {
            What::Paths => settings::words(p, false, false, FIXES),
            What::Glass | What::Water => settings::pane_words(p, false, false, matches!(what, What::Water), FIXES),
        };
        // SAFETY: the caller's list, with all that is bound in it alive.
        unsafe {
            self.bind(list, &words);
            let mut mark = |_| {};
            let mut steps = Steps::new(&self.tracer, list, fast, &mut mark);
            match what {
                What::Paths => steps.paths(&words, self.groups, false),
                _ => steps.panes(matches!(what, What::Water), self.groups),
            }
        }
        tracer::all_is_seen(list);
    }

    /// The next frame, as "begin" and "newFrame" count it: no pixel of glass or water is listed yet. (Else their rows grow from frame to frame, past the
    /// memory they have.)
    unsafe fn count(&self, list: &ID3D12GraphicsCommandList7, tick: u32) {
        let (glass, water) = (off("OFF_GLASS") as u64, off("OFF_WATER") as u64);
        let words = [(0, tick), (92, tick), (glass, tick), (glass + 176, 0), (water, tick), (water + 176, 0), (water + 180, 0)].map(|(at, value)| D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: self.tracer.world_at() + at, Value: value });
        // SAFETY: words of a live buffer.
        unsafe { list.WriteBufferImmediate(words.len() as u32, words.as_ptr(), None) };
        tracer::all_is_seen(list);
    }

    fn whole(size: [u32; 2]) -> Option<Stage> {
        let gpu = Gpu::get().filter(|_| programs::there())?;
        let tracer = Tracer::make(&gpu.device, 0, &|| false).unwrap();
        Some(Stage::new(gpu, tracer, size))
    }
}

/// Glass, water and all the light of some frames, with the passes one after the other and side by side: the picture is the same to the bit, and so is what is
/// kept for the next one.
#[test]
#[ignore = "a driver takes minutes for these programs the first time"]
fn frames_are_the_same_side_by_side() {
    let Some(stage) = Stage::whole([1280, 720]) else { return };
    const FRAMES: u32 = 4;
    let (pixels, shown) = (world::SIZES[0] as usize, 1280 * 720);
    let parts = [
        ("light", off("OFF_LIGHT"), shown * 8),
        ("what is mirrored", off("OFF_GLOW"), shown * 8),
        ("light from behind", off("OFF_THRU"), shown * 4),
        ("sun", off("OFF_SUN"), pixels * 4),
        ("ways kept", off("OFF_PATHS"), pixels * 32),
        ("haze", off("OFF_FOG"), 64 + 64 * 36 * 24 * 16),
        ("lamp grid", off("OFF_GRID"), 1_769_472),
        ("lamps", off("OFF_READY"), 35_072),
        ("glass", off("OFF_GLASS") + 256 + pixels * 12, pixels * 24),
        ("water", off("OFF_WATER") + 256, pixels * 16),
    ];
    for profile in [1, 2] {
        let after = |fast| {
            // SAFETY: a list of our own that is run to its end.
            stage.gpu.run(|list| unsafe {
                stage.begin_anew(list);
                for frame in 0..FRAMES {
                    stage.count(list, TICK + 1 + frame);
                    stage.steps(list, What::Glass, profile, fast);
                    stage.steps(list, What::Water, profile, fast);
                    stage.steps(list, What::Paths, profile, fast);
                }
            });
            let mut all = stage.gpu.read_buffer(stage.tracer.buffer(), 0, world::size_for(world::SIZES[0]));
            // (The row of lamps whose light bounces is filled by whichever thread comes first.)
            let row = off("OFF_READY") + 32768;
            let many = word(&all, row + 4);
            all[row + 16..row + 16 + 4 * many].as_chunks_mut::<4>().0.sort_unstable();
            all
        };
        // (What the order of threads alone changes is seen between two of one kind.)
        let all = [false, false, true, true].map(after);
        for (name, at, many) in parts {
            let of = |i: usize, j: usize| differ(&all[i][at..at + many], &all[j][at..at + many]);
            let filled = all[0][at..at + many].iter().filter(|b| **b != 0).count();
            println!("{}, {name}: {filled} bytes of {many}; words that differ: {} by itself, {} side by side, {} by itself then", PROFILES[profile].name, of(0, 1), of(0, 2), of(2, 3));
            assert!(filled > 0, "{name}: nothing is there");
            assert_eq!([of(0, 1), of(0, 2), of(2, 3)], [0; 3], "{name}");
        }
    }
    let said = stage.gpu.complaints();
    assert!(said.is_empty(), "{said:#?}");
}

/// Times for people. No ray meets anything here, so what the rays themselves take is the least there can be.
#[test]
#[ignore = "a measurement"]
fn what_waiting_costs() {
    let size = if std::env::var("TEQUILA_VIPT_SMALL").is_ok() { [1280, 720] } else { [1707, 960] };
    let Some(stage) = Stage::whole(size) else { return };
    const TIMES: usize = 200;
    let (device, queue) = (&stage.gpu.device, &stage.gpu.queue);
    let mut stamps: Option<ID3D12QueryHeap> = None;
    // SAFETY: plain creations, and lists of our own that are run to their end.
    unsafe {
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 4, NodeMask: 0 }, &mut stamps).unwrap();
        let stamps = stamps.unwrap();
        let times = committed(device, D3D12_HEAP_TYPE_DEFAULT, 32, D3D12_RESOURCE_FLAG_NONE);
        let rate = queue.GetTimestampFrequency().unwrap() as f64;
        for what in [What::Paths, What::Glass, What::Water] {
            stage.gpu.run(|list| stage.begin_anew(list));
            let mut all = [Vec::new(), Vec::new()];
            for turn in 0..TIMES {
                // (Which is first changes with each turn.)
                let order = [turn % 2 == 1, turn % 2 == 0];
                stage.gpu.run(|list| {
                    for (i, fast) in order.into_iter().enumerate() {
                        stage.count(list, TICK + 1 + (2 * turn + i) as u32);
                        list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 2 * i as u32);
                        stage.steps(list, what, 1, fast);
                        list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 2 * i as u32 + 1);
                    }
                    list.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 4, &times, 0);
                });
                let read = stage.gpu.read_buffer(&times, 0, 32);
                let at = |i: usize| u64::from_le_bytes(read.as_chunks::<8>().0[i]) as f64;
                for (i, fast) in order.into_iter().enumerate() {
                    all[usize::from(fast)].push((at(2 * i + 1) - at(2 * i)) / rate * 1e6);
                }
            }
            let [turns, beside] = all.map(|mut of| {
                of.drain(..TIMES / 5);
                of.sort_by(f64::total_cmp);
                [of[of.len() / 4], of[of.len() / 2], of[of.len() * 3 / 4]]
            });
            println!("{what:?}: one after the other {turns:.1?} us, side by side {beside:.1?} us (quartiles); {:.1} us less", turns[1] - beside[1]);
        }
    }
}
