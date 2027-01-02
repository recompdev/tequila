use super::*;
use crate::render::compiled::Compiled;
use crate::render::compiled::tests::folder as test_folder;
use crate::render::bindings::tests::{COMPUTE, Data, PIXEL};
use crate::render::pack::{name, tests::{pack as pack_of, real}};
use crate::render::pipelines::tests::compiled as program;
use crate::render::testgpu::Gpu;

/// The other process of [`another_process_compiles_what_is_missing`]: its folder.
const OTHER: &str = "TEQUILA_TEST_COMPILES";

/// Windows' file is taken for good whatever it has: what is made here is too little to say.
fn by_another(other: Command, look: &mut dyn FnMut(Far) -> bool) -> Result<(bool, Option<Place>), String> {
    super::by_another(other, look, &|_, _| true)
}

#[test]
fn as_many_compile_as_there_is_memory_for() {
    const GIB: u64 = 1 << 30;
    assert_eq!([None, Some(40 * GIB), Some(6 * GIB), Some(GIB)].map(|left| as_many_as(24, left)), [22, 22, 16, 4]);
    assert_eq!([4, 2, 1].map(|processors| as_many_as(processors, Some(GIB))), [2, 1, 1]);
}

#[test]
fn a_preparation_goes_by_our_own_programs_and_lists() {
    let of = goes_by(b"a card", "0123:7", false, b"");
    let has = |part: &[u8]| of.windows(part.len()).any(|w| w == part);
    assert!(of.starts_with(b"a card") && has(OFTEN) && has(created::MET) && has(b"0123:7"));
    assert!(has(&super::super::pack::ours().to_le_bytes()), "a version with other programs of its own prepares again");
    assert!(has(&super::super::renewed::named().to_le_bytes()), "and one with newer programs, or another choice of them");
    assert_eq!(has(b"static aniso 16"), super::super::samplers::programs_finer(), "other samplers in programs are other pipelines");
    let listed = goes_by(b"a card", "0123:7", true, b"");
    assert!(listed.starts_with(&of) && listed.len() > of.len(), "shadows kept without their depth bias have other names");
    let packed = goes_by(b"a card", "0123:7", false, b"mesh pack 1");
    let packed_all = goes_by(b"a card", "0123:7", false, b"mesh pack all");
    assert!(packed.starts_with(&of) && packed.len() > of.len() && packed_all != packed, "packed mesh pairs have other names");
}

#[test]
fn nothing_is_missing_only_for_what_was_looked_at() {
    use ReadyState::{Missing, WithoutWindowsCache};
    let folder = test_folder("ready");
    std::fs::create_dir_all(&folder).unwrap();
    let file = |name: &str, bytes: usize| {
        let path = folder.join(name);
        std::fs::write(&path, vec![1; bytes]).unwrap();
        path
    };
    let (pack, list, kept) = (file("render.pack", 100), file("render.pipelines", 50), file(compiled::LIST, 64 + 48));
    let from = |program: &str, head: &[u8]| Ready::new(&folder, Path::new(program), head, &[pack.clone(), list.clone(), folder.join("not there")]);
    let ready = |head: &[u8]| from(r"D:\Games\VI\larp.exe", head);
    assert_eq!(ready(b"a card").check(), Missing, "nobody looked yet");
    ready(b"a card").say(None).unwrap();
    assert_eq!(ready(b"a card").check(), WithoutWindowsCache);
    assert_eq!(ready(b"another driver").check(), Missing);
    // Windows keeps its half for one path, however that is written.
    assert_eq!(from(r"d:\games\vi\LARP.exe", b"a card").check(), WithoutWindowsCache);
    assert_eq!(from(r"D:\Games\Other\larp.exe", b"a card").check(), Missing);
    // More is kept than then: that is as good. Less: somebody deleted it.
    file(compiled::LIST, 64 + 2 * 48);
    assert_eq!(ready(b"a card").check(), WithoutWindowsCache);
    file(compiled::LIST, 64);
    assert_eq!(ready(b"a card").check(), Missing);
    std::fs::remove_file(&kept).unwrap();
    assert_eq!(ready(b"a card").check(), Missing);
    file(compiled::LIST, 64 + 48);
    assert_eq!(ready(b"a card").check(), WithoutWindowsCache);
    // Another list, or the same one as another file.
    file("render.pipelines", 51);
    assert_eq!(ready(b"a card").check(), Missing);
    ready(b"a card").say(None).unwrap();
    let other = std::time::SystemTime::now() + Duration::from_secs(100);
    std::fs::File::options().write(true).open(&list).unwrap().set_modified(other).unwrap();
    assert_eq!(ready(b"a card").check(), Missing);
    ready(b"a card").say(None).unwrap();
    assert_eq!(ready(b"a card").check(), WithoutWindowsCache);
    ready(b"a card").no_longer();
    assert_eq!(ready(b"a card").check(), Missing);
    // Where Windows keeps its half there is nothing any more.
    ready(b"a card").say(Some(&Place { name: "0".into(), made: 5, bytes: 7 })).unwrap();
    assert_eq!(ready(b"a card").check(), Missing);
    // Cut short, or something else.
    let name = ready(b"a card").file.file_name().unwrap().to_string_lossy().into_owned();
    for bytes in [0, 8, 24, 47, 49] {
        file(&name, bytes);
        assert_eq!(ready(b"a card").check(), Missing, "{bytes} bytes");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// A preparation in `folder` of so many pipelines for a card of NVIDIA's, and what is made of it with Windows' file so long.
fn concludes(folder: &Path, names: u64, bytes: u64, whole: bool) -> (bool, Option<(u64, Place)>) {
    let mut head = [1; compiled::HEAD];
    head[8..12].copy_from_slice(&crate::render::driver_profile::NVIDIA.to_le_bytes());
    let place = Place { name: "a".into(), made: 5, bytes };
    let finished = Finished::open(folder, &head, &place).unwrap();
    (0..names).for_each(|n| finished.add(n.into()));
    drop(finished);
    std::fs::write(folder.join(compiled::LIST), [1; 64]).unwrap();
    let ready = Ready::new(folder, Path::new("game.exe"), b"card", &[]);
    ready.no_longer();
    let relied_on = ready.conclude(&head, Some(&place), whole);
    (relied_on, ready.said())
}

#[test]
fn nothing_counts_as_finished_that_windows_has_no_room_for() {
    let folder = test_folder("conclude");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let place = |bytes| Place { name: "a".into(), made: 5, bytes };
    let names = || folder.join("finished-a.bin").exists();
    let nowhere = Place { name: String::new(), made: 0, bytes: 0 };
    // It stays as it was made: the next start makes it all once more.
    assert_eq!(concludes(&folder, 5000, 4096, true), (false, None));
    assert!(!names());
    // That helped.
    assert_eq!(concludes(&folder, 5000, 50 << 20, true), (true, Some((64, place(50 << 20)))));
    assert!(names() && !folder.join("ungrown-a.bin").exists());
    // It did not: then the driver's own file is used, and no start compiles before play for it again.
    assert_eq!(concludes(&folder, 5000, 4096, true), (false, None));
    assert_eq!(concludes(&folder, 5000, 4096, true), (false, Some((64, nowhere))));
    // Broken off, nothing is said either way, but the names go.
    std::fs::remove_file(folder.join("ungrown-a.bin")).unwrap();
    assert_eq!(concludes(&folder, 5000, 4096, false), (false, None));
    assert!(!names());
    // Too few to say anything.
    assert_eq!(concludes(&folder, 10, 4096, true), (true, Some((64, place(4096)))));
    // All of `pipelines.bin` is there, and Windows has far too little for that: only where everything was gone through.
    std::fs::File::create(folder.join(compiled::CODE)).unwrap().set_len(MIN_CODE_FOR_CACHE_RATIO).unwrap();
    assert_eq!(concludes(&folder, 5000, 2 << 20, false), (true, None));
    assert!(names());
    assert_eq!(concludes(&folder, 5000, 2 << 20, true), (false, None));
    // Without a file of Windows' it is as it was.
    let ready = Ready::new(&folder, Path::new("game.exe"), b"card", &[]);
    assert!(!ready.conclude(&[1; compiled::HEAD], None, true));
    assert_eq!(ready.check(), ReadyState::WithoutWindowsCache);
    // Whoever has it looked at again has the one time again, too.
    assert!(folder.join("ungrown-a.bin").exists() && gone_from(&folder, false).unwrap() == 2 && !folder.join("ungrown-a.bin").exists());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_marker_of_an_earlier_version_is_looked_at_again_once() {
    let folder = test_folder("ready-versions");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join(compiled::LIST), [1; 64]).unwrap();
    let ready = Ready::new(&folder, Path::new("game.exe"), b"card", &[]);
    ready.say(None).unwrap();
    let new = std::fs::read(&ready.file).unwrap();
    for old in [b"HPCDONE2", b"HPCDONE3", b"HPCDONE4"] {
        std::fs::write(&ready.file, [&old[..], &new[Ready::TAG.len()..]].concat()).unwrap();
        assert_eq!(ready.check(), ReadyState::Missing);
        ready.no_longer();
        ready.say(None).unwrap();
        assert_eq!(ready.check(), ReadyState::WithoutWindowsCache);
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn windows_cache_ratio_keeps_driver_cache_when_truncated() {
    const MIB: u64 = 1 << 20;
    assert!(windows_cache_healthy(0, 0));
    assert!(windows_cache_healthy(10 * MIB, 511 * MIB));
    // (A whole one, after a complete preparation of 121,211 pipelines.)
    assert!(windows_cache_healthy(342 * MIB, 3788 * MIB));
    assert!(windows_cache_healthy(1500 * MIB, 3715 * MIB));
    assert!(!windows_cache_healthy(60 * MIB, 3715 * MIB));
    let code = 4000 * MIB;
    assert!(windows_cache_healthy(code / WHOLE_CACHE_PART, code));
    assert!(!windows_cache_healthy(code / WHOLE_CACHE_PART - 1, code));
}

#[test]
fn each_choice_of_the_players_has_a_marker_of_its_own() {
    use ReadyState::{Missing, WithoutWindowsCache};
    let folder = test_folder("ready-choices");
    std::fs::create_dir_all(&folder).unwrap();
    let (card, other) = ([7; compiled::HEAD], [8; compiled::HEAD]);
    let list = |card: [u8; compiled::HEAD], entries: usize| std::fs::write(folder.join(compiled::LIST), [&card[..], &vec![1; 48 * entries]].concat()).unwrap();
    let plain = |program: &str, card: &[u8], seconds: &str, pack: &[u8]| Ready::new(&folder, Path::new(program), &goes_by(card, seconds, false, pack), &[]);
    let of = |card: [u8; compiled::HEAD], seconds: &str| plain("game.exe", &card, seconds, b"").choices(seconds, b"", card);
    let of_pack = |card: [u8; compiled::HEAD], pack: &[u8]| plain("game.exe", &card, "", pack).choices("", pack, card);
    let start = |ready: &Ready| {
        let state = ready.check();
        if state == Missing {
            ready.no_longer();
            ready.say(None).unwrap();
        }
        state
    };
    list(card, 5);
    // There and back: each is looked at once.
    let states = ["", "0123:80", "", "0123:80", ""].map(|seconds| start(&of(card, seconds)));
    assert_eq!(states, [Missing, Missing, WithoutWindowsCache, WithoutWindowsCache, WithoutWindowsCache]);
    let pack_states = [b"".as_slice(), b"mesh pack 1", b"mesh pack all", b"", b"mesh pack 1"].map(|pack| start(&of_pack(card, pack)));
    assert_eq!(pack_states, [WithoutWindowsCache, Missing, Missing, WithoutWindowsCache, WithoutWindowsCache]);
    // As it was before, with one marker, every change is.
    assert_eq!(["", "0123:80", "", "0123:80"].map(|seconds| start(&plain("game.exe", &card, seconds, b""))), [Missing; 4]);
    // Some of what is kept was lost: what one choice compiles anew does not speak for the other, however long the list is then.
    list(card, 3);
    assert_eq!(start(&of(card, "")), Missing);
    list(card, 9);
    assert_eq!((start(&of(card, "")), of(card, "0123:80").check(), of_pack(card, b"mesh pack 1").check()), (WithoutWindowsCache, Missing, Missing));
    // Another driver's start takes away what the first one's say, the one marker of before too: the files are begun anew behind it.
    let before = plain("game.exe", &card, "0123:80", b"");
    start(&before);
    assert_eq!((before.check(), of(card, "").check()), (WithoutWindowsCache, WithoutWindowsCache));
    of(other, "").no_longer();
    assert_eq!((before.check(), of(card, "").check()), (Missing, Missing));
    assert_eq!(start(&of(card, "")), Missing);
    // Another driver began the files anew, and no start said so. Back with the first one nothing of it is there, though the list is longer.
    assert_eq!(start(&of(card, "0123:80")), Missing);
    list(other, 20);
    assert_eq!(of(card, "").check(), Missing);
    assert_eq!((start(&of(other, "")), start(&of(other, ""))), (Missing, WithoutWindowsCache));
    // The same choices of a program at another path, whose marker stays when this one's go.
    let elsewhere = plain("other.exe", &other, "", b"").choices("", b"", other);
    assert_eq!(start(&elsewhere), Missing);
    of(other, "").no_longer();
    assert_eq!((of(other, "").check(), elsewhere.check()), (Missing, WithoutWindowsCache));
    assert!(gone_from(&folder, false).unwrap() >= 2);
    assert_eq!(elsewhere.check(), Missing, "a player who wants it looked at again gets that for all choices");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn ready_requires_the_windows_cache_it_recorded() {
    const CHILD: &str = "TEQUILA_TEST_READY_CACHE";
    const FILE: &str = r"D3DSCache\abc\card_VEN_10DE.dxcache";
    if std::env::var_os(CHILD).is_none() {
        // Give only this test a private LOCALAPPDATA, without changing the environment of other tests.
        let local = test_folder("ready-local");
        let file = local.join(FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, [1; 100]).unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "render::prepare::tests::ready_requires_the_windows_cache_it_recorded"])
            .env(CHILD, "1")
            .env("LOCALAPPDATA", &local)
            .output().unwrap();
        std::fs::remove_dir_all(local).unwrap();
        assert!(result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"), "{result:?}");
        return;
    }
    let folder = test_folder("ready-place");
    std::fs::create_dir_all(&folder).unwrap();
    let ready = Ready::new(&folder, Path::new("game.exe"), b"card", &[]);
    let place = Place::among(&[FILE.to_owned()]).unwrap();
    ready.say(Some(&place)).unwrap();
    assert_eq!(ready.check(), ReadyState::Missing, "empty pipeline list");
    std::fs::write(folder.join(compiled::LIST), [1; 64]).unwrap();
    ready.say(Some(&place)).unwrap();
    assert_eq!(ready.check(), ReadyState::WithWindowsCache);
    assert_eq!(ready.said(), Some((64, place.clone())), "the marks of what Windows lost go by the same place");
    ready.say(Some(&Place { bytes: place.bytes + 1, ..place.clone() })).unwrap();
    assert_eq!(ready.check(), ReadyState::Missing, "Windows' file shrank");
    ready.say(Some(&Place { made: place.made + 1, ..place })).unwrap();
    assert_eq!(ready.check(), ReadyState::Missing, "Windows' file was replaced");
    ready.say(None).unwrap();
    assert_eq!(ready.check(), ReadyState::WithoutWindowsCache);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_says_that_nothing_is_missing_goes_first() {
    let folder = test_folder("gone-from");
    std::fs::create_dir_all(&folder).unwrap();
    let write = |name: &str| std::fs::write(folder.join(name), b"x").unwrap();
    let there = |name: &str| folder.join(name).exists();
    ["ready-1.bin", "finished-1.bin", compiled::LIST, "places.bin"].into_iter().for_each(write);
    // It cannot be removed as a file is.
    std::fs::create_dir(folder.join(compiled::CODE)).unwrap();
    assert!(gone_from(&folder, true).is_err());
    assert!(!there("ready-1.bin") && !there(compiled::LIST));
    std::fs::remove_dir(folder.join(compiled::CODE)).unwrap();
    let _ = std::fs::remove_file(folder.join("finished-1.bin"));
    ["ready-1.bin", compiled::LIST, compiled::CODE].into_iter().for_each(write);
    assert_eq!(gone_from(&folder, false).unwrap(), 1, "only what says that nothing is missing");
    assert!(there(compiled::LIST) && there(compiled::CODE));
    assert_eq!(gone_from(&folder, true).unwrap(), 2);
    assert!(there("places.bin"));
    // Whoever has it looked at again may have what Windows lost repaired once more; what waits to be repaired still is.
    ["ready-1.bin", "repaired-1.bin", "stale-1.bin", "finished-1.bin"].into_iter().for_each(write);
    assert_eq!(gone_from(&folder, false).unwrap(), 2);
    assert!(there("stale-1.bin") && there("finished-1.bin"));
    assert_eq!(gone_from(&folder, true).unwrap(), 2);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn compiler_and_game_share_the_sampler_probe_with_either_cache() {
    use windows::core::Interface;
    const CHILD: &str = "TEQUILA_TEST_CACHE_FOLDER";
    const WINDOWS: &str = "TEQUILA_TEST_WINDOWS_CACHE";
    const PROBE: &str = "LARP_PC_PREPARE_PROBE_DEV";
    let Some(gpu) = Gpu::get() else { return };
    if let Some(folder) = std::env::var_os(CHILD).map(PathBuf::from) {
        // As in card setup, reserve the game's sampler slots before cache control.
        let _samplers = crate::render::sampler_places::take(&gpu.device).unwrap();
        let mode = std::env::var(WINDOWS).unwrap();
        if only_compiles().is_some() {
            let (_compiled, finished, _) = compiler_caches(&gpu.device, &gpu.queue, &folder).unwrap();
            assert_eq!(finished.is_some(), Place::among(&driver::files()).is_some());
            let compiler = gpu.device.as_raw() as usize;
            let events = driver::CACHE_EVENTS.take();
            let on_compiler: Vec<_> = events.iter().filter(|(_, id)| *id == compiler).map(|&(op, _)| op).collect();
            assert_eq!(on_compiler.len(), 2, "{events:?}");
            assert_eq!(on_compiler[1], "wake", "cache policy must precede the first compiler wake");
            match mode.as_str() {
                "probe" => {
                    let on_probe: Vec<_> = events.iter().take_while(|(_, id)| *id != compiler).map(|&(op, _)| op).collect();
                    let expected: &[&str] = if finished.is_some() { &["disable", "wake"] } else { &["disable", "wake", "enable"] };
                    assert_eq!(on_probe, expected, "the driver's own file is off before the probe wakes the driver");
                    assert_eq!(events.len(), on_probe.len() + 2);
                    assert_eq!(on_compiler[0], if finished.is_some() { "disable" } else { "keep" });
                }
                // No second device unless it is asked for, and the driver's own file stays while everything is compiled (#116).
                "auto" | "off" | "keep" => assert_eq!(events, [("keep", compiler), ("wake", compiler)]),
                "disable" => assert_eq!(events, [("disable", compiler), ("wake", compiler)]),
                _ => unreachable!(),
            }
        } else {
            // Exercise both decisions even on a machine that only uses one of the two caches.
            let (compiled, _, _, _) = kept(&gpu.device, &gpu.queue, Some(&folder), mode == "disable");
            assert!(compiled.is_some(), "the sampler probe must pass");
        }
        assert_eq!(gpu.complaints(), Vec::<String>::new());
        return;
    }
    // Cache control and the driver's sampler table both outlive an individual pipeline.
    for mode in ["auto", "off", "probe", "keep", "disable"] {
        let folder = test_folder("cache-probe");
        let run = |compile: &str| {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", "render::prepare::tests::compiler_and_game_share_the_sampler_probe_with_either_cache"])
                .env(CHILD, &folder)
                .env(WINDOWS, mode)
                .env(COMPILES, compile)
                .env_remove(PROBE)
                .env_remove("LARP_PC_DRIVER_CACHE");
            if mode == "off" || mode == "probe" {
                command.env(PROBE, if mode == "probe" { "1" } else { "0" });
            } else if compile == "one" && mode != "auto" {
                command.env("LARP_PC_DRIVER_CACHE", if mode == "disable" { "0" } else { "1" });
            }
            let result = command.output().unwrap();
            assert!(result.status.success() && String::from_utf8_lossy(&result.stdout).contains("1 passed"), "{result:?}");
            std::fs::read(folder.join("places.bin")).unwrap()
        };
        let compiled = run("one");
        assert_eq!(run("0"), compiled, "the game should reuse the compiler's sampler probe");
        std::fs::remove_dir_all(folder).unwrap();
    }
}

#[test]
fn the_other_process_is_told_which_forms_are_wanted() {
    let name = |all: &[(u64, u8)]| all.iter().map(|(hash, form)| format!("{hash:016x}:{form}")).collect::<Vec<_>>().join(",");
    let all = raw::forms();
    let back: Vec<_> = named_in(&name(&all)).collect();
    assert_eq!(back.len(), all.len());
    assert!(back.iter().zip(&all).all(|((of, quad), (hash, form))| (of.compute, of.form, *quad) == (Some(*hash), *form, false)));
    assert_eq!(named_in("").count(), 0);
}

#[test]
fn both_see_the_same_sheet() {
    let one = Shared::new().unwrap();
    // (The other process has a handle of its own for the same memory.)
    let mut same = HANDLE::default();
    // SAFETY: plain calls about this process.
    unsafe {
        use windows::Win32::Foundation::{DUPLICATE_SAME_ACCESS, DuplicateHandle};
        use windows::Win32::System::Threading::GetCurrentProcess;
        let own = GetCurrentProcess();
        DuplicateHandle(own, one.memory.0, own, &mut same, 0, false, DUPLICATE_SAME_ACCESS).unwrap();
    }
    let other = Shared::of(Owned(same)).unwrap();
    assert_eq!((other.far(), other.names()), (Far::default(), Vec::new()));
    let far = Far { looked: 20, missing: 9, made: 3, work: 700, done: 500, early: 600, early_done: 450, first: 2 };
    other.is(far);
    let names = [r"NVIDIA\DXCache\0002a91ab3aa6b95.nvph", r"D3DSCache\c20a976f3ebf293a\A.dxcache-shm"].map(str::to_owned);
    other.write(&names);
    assert_eq!((one.far(), one.names()), (far, names.to_vec()));
    // More than there is room for: whole names, as many as fit.
    let many: Vec<String> = (0..1000).map(|i| format!("a file with number {i:04}")).collect();
    other.write(&many);
    let read = one.names();
    assert_eq!(read, many[..read.len()]);
    assert_eq!(read.len(), (16 << 10) / (many[0].len() + 1));
}

#[test]
fn how_long_it_takes_follows_the_last_half_minute() {
    let (mut speed, began) = (Speed::default(), Instant::now());
    let far = |done, work| Far { looked: 7, missing: 5, made: 1, work, done, ..Far::default() };
    let mut at = |s: u64, done| speed.left(began + Duration::from_secs(s), far(done, 10_000)).map(|l| l.as_secs());
    assert_eq!((at(0, 0), at(3, 300)), (None, None), "too early to say");
    assert_eq!(at(10, 1000), Some(90));
    // From here on it is ten times slower; half a minute later nothing of the first is counted any more.
    for s in 11..=60 {
        at(s, 1000 + 10 * (s as u32 - 10));
    }
    assert_eq!(at(61, 1510), Some(849));
    assert_eq!(at(62, 10_000), Some(0));
    // Nothing done for long: nobody knows.
    let mut speed = Speed::default();
    assert_eq!((speed.left(began, far(5, 10)), speed.left(began + Duration::from_secs(9), far(5, 10))), (None, None));
}

/// "Play now" still waits for compute, even when graphics work has finished too.
#[test]
fn nobody_begins_without_the_compute_programs() {
    let far = Far { looked: 9, missing: 5, made: 1, work: 1000, done: 100, early: 400, early_done: 100, first: 1 };
    assert!(!Far::default().enough() && !Far { missing: 0, first: 0, ..far }.enough(), "nobody knows yet what is missing");
    assert!(!far.enough() && Far { first: 0, ..far }.enough());
    assert_eq!((far.early().work, far.early().done, Far { done: 700, ..far }.early().done), (400, 100, 100));
    assert_eq!(Far { done: 700, early_done: 400, first: 0, ..far }.early().done, 400);
    let draws = |pixel| Pipeline { compute: None, mesh: None, vertex: Some(1), pixel: Some(pixel), graphics: None, form: 0 };
    let computes = |hash| Pipeline::compute(hash, 0);
    let wanted = [(0, (draws(900), false)), (0, (computes(5), false)), (3, (computes(70), false)), (3, (computes(80), false))];
    let missing: Vec<_> = (0..4).map(|i| (i, Missing::Whole)).collect();
    let work = |p: &Pipeline| p.compute.or(p.pixel).unwrap() as u32;
    assert_eq!(in_turn(&wanted, &missing, &work), [(1, 5), (3, 80), (2, 70), (0, 900)]);
}

#[test]
fn work_is_shared_and_can_be_broken_off() {
    let done = Mutex::new(Vec::new());
    let mut looked = 0;
    let whole = each(100, 4, &mut |n| {
        looked = n;
        true
    }, &|i| lock(&done).push(i));
    let mut all = lock(&done).clone();
    all.sort_unstable();
    assert_eq!((whole, all, looked), (true, (0..100).collect(), 100));
    // What is begun is brought to its end, and no more is begun.
    let count = AtomicUsize::new(0);
    let whole = each(1_000_000, 4, &mut |_| false, &|_| {
        std::thread::sleep(Duration::from_millis(1));
        count.fetch_add(1, Relaxed);
    });
    assert!(!whole && count.load(Relaxed) < 1000, "{}", count.load(Relaxed));
    assert!(each(0, 4, &mut |_| true, &|_| unreachable!()));
}

#[test]
fn what_is_wanted_most_goes_first_and_the_same_programs_not_at_once() {
    // A pipeline of a mesh and a pixel program, which cost as much as their sum.
    let of = |mesh: u64, pixel: u64| Pipeline { compute: None, mesh: Some(mesh), vertex: None, pixel: Some(pixel), graphics: None, form: 0 };
    let wanted = [
        (0, (of(1, 5), false)),
        (0, (of(1, 5), false)),
        (0, (of(90, 5), false)),
        // (Another form of the pixel program: the driver does not know that one.)
        (0, (of(1, 5), true)),
        (2, (of(1, 5), false)),
        (2, (of(1, 60), false)),
        (2, (of(300, 60), false)),
        (2, (of(1, 60), false)),
    ];
    let work = |p: &Pipeline| (p.mesh.unwrap() + p.pixel.unwrap()) as u32;
    let whole = |all: &[usize]| all.iter().map(|&i| (i, Missing::Whole)).collect::<Vec<_>>();
    let all = whole(&(0..wanted.len()).collect::<Vec<_>>());
    assert_eq!(in_turn(&wanted, &all, &work), [(2, 95), (0, 6), (3, 6), (1, AGAIN), (6, 360), (5, 61), (4, AGAIN), (7, AGAIN)]);
    // What was compiled in an earlier start is nothing the driver still knows.
    assert_eq!(in_turn(&wanted, &whole(&[1, 4, 7]), &work), [(1, 6), (7, 61), (4, AGAIN)]);
    assert!(in_turn(&wanted, &[], &work).is_empty());
    // Where the first half is kept, there is less to do.
    let some = [(5, Missing::Rest), (6, Missing::Rest), (7, Missing::Whole)];
    assert_eq!(in_turn(&wanted, &some, &work), [(6, 60), (5, 11), (7, AGAIN)]);
}

#[test]
fn fast_is_default_only_in_the_compiler_and_zero_restores_the_original_path() {
    const CHILD: &str = "TEQUILA_TEST_PREPARE_FAST";
    if let Ok(expected) = std::env::var(CHILD) {
        assert_eq!(fast(), expected != "stock");
        assert_eq!(lpt(), expected == "lpt");
        // Exercise the selected scheduler, pack, writer and scan together.
        without_a_list_the_compute_programs_are_compiled();
        mixed_compiler_jobs();
        return;
    }
    for (compiler, setting, order, expected) in [
        (true, None, None, "lpt"),
        (true, Some("1"), Some("1"), "lpt"),
        (true, None, Some("0"), "spread"),
        (true, Some("0"), Some("1"), "stock"),
        (false, Some("1"), Some("1"), "stock"),
    ] {
        let mut run = Command::new(std::env::current_exe().unwrap());
        run.args(["--exact", "render::prepare::tests::fast_is_default_only_in_the_compiler_and_zero_restores_the_original_path", "--nocapture"])
            .env(CHILD, expected).env_remove(FAST).env_remove(LPT).env_remove(COMPILES);
        if compiler {
            run.env(COMPILES, "one");
        }
        if let Some(setting) = setting {
            run.env(FAST, setting);
        }
        if let Some(order) = order {
            run.env(LPT, order);
        }
        let child = run.output().unwrap();
        let output = String::from_utf8_lossy(&child.stdout);
        print!("{output}");
        eprint!("{}", String::from_utf8_lossy(&child.stderr));
        assert!(child.status.success() && output.contains("1 passed"), "{output}");
    }
}

/// Run in each compiler mode above. The ordinary lookup must find every variant
/// under its original name, including triangles and rectangles sharing a vertex shader.
fn mixed_compiler_jobs() {
    use crate::render::bindings::tests::VERTEX;
    use crate::render::desc::TOPOLOGY_RECTANGLES;
    use windows::Win32::Graphics::Direct3D12::D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE;
    use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_D32_FLOAT;

    let Some(gpu) = Gpu::get() else { return };
    let Some(vertex) = program("vs_6_0", "float4 main(uint i : SV_VertexID) : SV_Position { return float4(i == 1, i == 2, 0, 1); }") else { return };
    let compute = program("cs_6_0", "[numthreads(1,1,1)] void main() {}").unwrap();
    let pack = Arc::new(pack_of("mixed-compile", &[
        (1, 1, 0, Data::of(VERTEX).written(), vertex),
        (2, 3, 0, Data::of(COMPUTE).written(), compute),
    ]));
    let mut drawn: Vec<_> = (1..=8).map(|mask| {
        let mut g = created::plain();
        g.depth_format = DXGI_FORMAT_D32_FLOAT;
        g.sample_mask = mask;
        g.topology = if mask % 2 == 0 { TOPOLOGY_RECTANGLES } else { D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE.0 };
        (Pipeline { compute: None, vertex: Some(1), mesh: None, pixel: None, form: 0, graphics: Some(g) }, false)
    }).collect();
    // Each of them as three shadows, which differ in their depth bias alone: one more each to compile where the list sets that, three where it does not.
    let shadows: Vec<_> = [0.5, 0.25, 0.125].iter().flat_map(|&clamp| drawn[..8].iter().cloned().map(move |(mut of, quad)| {
        if let Some(g) = &mut of.graphics {
            g.rasterizer.DepthBiasClamp = clamp;
        }
        (of, quad)
    })).collect();
    let all_made = 9 + if crate::render::list_bias::on(&gpu.device) { 8 } else { shadows.len() as u32 };
    drawn.extend(shadows);
    let folder = test_folder("mixed-compile");
    let kept = Compiled::open(&folder, compiled::card(&gpu.device).unwrap()).unwrap();
    let pipelines = Pipelines::with(&gpu.device, pack.clone(), 0, Some(kept)).unwrap().finishing(None);
    for expected in [all_made, 0] {
        let last = std::cell::Cell::new(Far::default());
        all(&pipelines, &pack, &[], drawn.clone(), 4, When::Before, None, &std::collections::HashMap::new(), &|far| { last.set(far); true }).unwrap();
        let far = last.get();
        assert_eq!((far.missing, far.made, far.first), (expected, expected, 0));
        assert_eq!((far.done, far.early_done), (far.work, far.early));
        for (of, quad) in &drawn {
            assert_eq!(pipelines.missing(of, *quad).unwrap().0, Missing::Nothing);
        }
        assert_eq!(pipelines.missing(&Pipeline::compute(2, 0), false).unwrap().0, Missing::Nothing);
    }
    drop(pipelines);
    assert_eq!(crate::d3d::tests::complaints(&gpu.device), Vec::<String>::new());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn longest_seeds_use_stage_bytes_then_sibling_count_then_input_order() {
    use crate::render::bindings::tests::{MESH, VERTEX};
    use crate::render::pipelines::shader_bytes;
    let pack = pack_of("lpt", &[
        (1, 3, 0, Data::of(COMPUTE).written(), vec![0; 50]),
        (1, 3, 80, Data::of(COMPUTE).written(), vec![0; 350]),
        (2, 3, 0, Data::of(COMPUTE).written(), vec![0; 200]),
        (3, 3, 0, Data::of(COMPUTE).written(), vec![0; 200]),
        (4, 3, 0, Data::of(COMPUTE).written(), vec![0; 200]),
        (10, 1, 0, Data::of(VERTEX).written(), vec![0; 60]),
        (11, 2, 0, Data::of(PIXEL).written(), vec![0; 40]),
        (11, 0, 0, Data::of(PIXEL).written(), vec![0; 340]),
        (12, 4, 0, Data::of(MESH).written(), vec![0; 160]),
        (13, 2, 0, Data::of(PIXEL).written(), vec![0; 140]),
    ]);
    let compute = |h, form| (0, (Pipeline::compute(h, form), false));
    let draw = |h, pixel, quad| (0, (Pipeline {
        mesh: (h == 12).then_some(h), vertex: (h == 10).then_some(h), pixel: Some(pixel), compute: None,
        graphics: Some(created::plain()), form: 0,
    }, quad));
    let wanted = [
        compute(1, 0), draw(10, 11, false), compute(2, 0), compute(2, 0), compute(2, 0),
        draw(12, 11, false), draw(12, 11, false), draw(10, 13, false), compute(3, 0), compute(4, 0),
        draw(10, 11, true), compute(1, 80), draw(10, 13, false), draw(12, 11, false),
    ];
    let mut missing: Vec<_> = (0..wanted.len()).map(|i| (i, Missing::Whole)).collect();
    missing[2].1 = Missing::Rest; // 3 becomes the seed of 2 and 4.
    missing[10].1 = Missing::Rest; // The biggest graphics seed has discounted work.
    let bytes = |k: usize| {
        let (of, quad) = &wanted[missing[k].0].1;
        shader_bytes(&pack, of, *quad)
    };
    assert_eq!([0, 1, 3, 5, 7, 10, 11].map(bytes), [50, 100, 200, 200, 200, 400, 350]);
    let (stock, spread) = PairGate::new(&wanted, &missing, 22, &|_| 120, None);
    assert_eq!(spread.take(), Some((0, true)));
    for _ in 0..16 {
        let (costs, gate) = PairGate::new(&wanted, &missing, 22, &|_| 120, Some(&bytes));
        assert_eq!(costs, stock);
        // Model nine concurrent starts. No sibling can run until its own seed finishes.
        let seeds = [11, 3, 8, 9, 0, 10, 5, 7, 1];
        for k in seeds {
            assert_eq!(gate.take(), Some((k, true)));
        }
        assert_eq!(gate.take(), None);
        for k in seeds {
            gate.finished(k);
        }
        for k in [4, 2, 12, 13, 6] {
            assert_eq!(gate.take(), Some((k, false)));
        }
        assert_eq!(gate.take(), None);
    }
}

fn paired_jobs(groups: usize, count: usize) -> (PairGate, Vec<(u8, Wanted)>) {
    let mut wanted = Vec::with_capacity(count);
    for i in 0..count {
        let g = i % groups;
        let p = if g == 0 {
            Pipeline::compute(42, 0)
        } else {
            Pipeline { compute: None, mesh: Some((g / 4) as u64), vertex: None, pixel: Some((g / 20) as u64),
                graphics: None, form: (g % 2) as u8 }
        };
        wanted.push(((g % 5) as u8, (p, g % 4 >= 2)));
    }
    let missing: Vec<_> = (0..wanted.len()).map(|i| (i, if i % 7 == 0 { Missing::Rest } else { Missing::Whole })).collect();
    (PairGate::new(&wanted, &missing, 22, &|_| 900, Some(&|i| i % groups)).1, wanted)
}

#[test]
fn every_index_once_after_its_own_seed_even_with_a_slow_tail() {
    const GROUPS: usize = 257;
    const COUNT: usize = 114_493;
    let (gate, wanted) = paired_jobs(GROUPS, COUNT);
    let done: Vec<_> = (0..wanted.len()).map(|_| AtomicU8::new(0)).collect();
    let start = Instant::now();
    let run = |i: usize| {
        let first_index = i % GROUPS;
        let seed = if first_index % 7 == 0 { first_index + GROUPS } else { first_index };
        assert_eq!(done[i].swap(1, Acquire), 0, "duplicate {i}");
        if i != seed {
            assert_eq!(done[seed].load(Acquire), 2, "overlap {seed} and {i}");
        } else if i % 7 == 1 {
            std::thread::sleep(Duration::from_millis(2));
        } else {
            std::thread::yield_now();
        }
        done[i].store(2, Release);
    };
    let mut progress = 0;
    assert!(dispatch(wanted.len(), 22, Some(&gate), &mut |n| {
        progress = n;
        start.elapsed() < Duration::from_secs(15)
    }, &run, || Ok(22)).unwrap());
    assert_eq!(progress, wanted.len());
    assert!(done.iter().all(|d| d.load(Acquire) == 2));
    assert!(gate.take().is_none());
}

#[test]
fn newest_siblings_preempt_seeds_and_late_compute_preempts_graphics() {
    let draw = |v| (0, (Pipeline { vertex: Some(v), mesh: None, pixel: None, compute: None, graphics: None, form: 0 }, false));
    let compute = |c| (0, (Pipeline::compute(c, 0), false));
    let wanted = [
        draw(1), draw(2), draw(3), compute(4), compute(5), compute(6),
        draw(1), draw(2), draw(2), compute(4), compute(5), compute(6), compute(6),
    ];
    let missing: Vec<_> = (0..wanted.len()).map(|i| (i, Missing::Whole)).collect();
    let (_, gate) = PairGate::new(&wanted, &missing, 4, &|_| 100, None);
    assert_eq!(gate.take(), Some((3, true)));
    gate.finished(3);
    assert_eq!(gate.take(), Some((9, false)));
    for seed in [4, 5, 0, 1] {
        assert_eq!(gate.take(), Some((seed, true)));
    }
    gate.finished(0);
    gate.finished(1);
    assert_eq!(gate.take(), Some((8, false)));
    gate.finished(4);
    gate.finished(5);
    for sibling in [12, 11, 10, 7, 6] {
        assert_eq!(gate.take(), Some((sibling, false)));
    }
    assert_eq!(gate.take(), Some((2, true)));
    gate.finished(2);
    assert_eq!(gate.take(), None);

    // The rollback dispatch consumes the original sorted list, with no pair callbacks.
    let stock = in_turn(&wanted, &missing, &|_| 100);
    let order = Mutex::new(Vec::new());
    assert!(each(stock.len(), 1, &mut |_| true, &|i| lock(&order).push(stock[i].0)));
    assert_eq!(*lock(&order), [3, 4, 5, 9, 10, 11, 12, 0, 1, 2, 6, 7, 8]);
}

#[test]
fn graphics_can_finish_a_family_while_the_compute_seed_is_still_running() {
    // Job 2 (Whole) replaces 0 (Rest) as compute seed, and job 1 releases 3.
    let (gate, wanted) = paired_jobs(2, 4);
    let (sent, received) = std::sync::mpsc::channel();
    let received = Mutex::new(received);
    let done = Mutex::new(Vec::new());
    let run = |i| {
        if i == 2 {
            lock(&received).recv_timeout(Duration::from_secs(5)).expect("graphics blocked behind compute");
        }
        lock(&done).push(i);
        if i == 3 {
            sent.send(()).unwrap();
        }
    };
    assert!(dispatch(wanted.len(), 2, Some(&gate), &mut |_| true, &run, || Ok(2)).unwrap());
    assert_eq!(*lock(&done), [1, 3, 2, 0]);
}

#[test]
fn seeds_spread_both_stages_and_unrelated_siblings_are_ready_at_once() {
    let draw = |m, p| (0, (Pipeline { mesh: Some(m), pixel: Some(p), compute: None, vertex: None, graphics: None, form: 0 }, false));
    let wanted = [draw(9, 9), draw(9, 8), draw(8, 9), draw(4, 4), draw(3, 3), draw(9, 9), draw(4, 4)];
    let missing: Vec<_> = (0..wanted.len()).map(|i| (i, Missing::Whole)).collect();
    let (costs, gate) = PairGate::new(&wanted, &missing, 3, &|p| (p.mesh.unwrap() + p.pixel.unwrap()) as u32, None);
    assert_eq!(costs, [18, 17, 17, 8, 6, AGAIN, AGAIN]);
    assert_eq!(gate.take(), Some((0, true)));
    assert_eq!(gate.take(), Some((3, true)));
    gate.finished(3);
    assert_eq!(gate.take(), Some((6, false)));
    for k in [4, 1, 2] {
        assert_eq!(gate.take(), Some((k, true)));
        gate.finished(k);
    }
    assert_eq!(gate.take(), None);
    gate.finished(0);
    assert_eq!(gate.take(), Some((5, false)));
    assert_eq!(gate.take(), None);
}

#[test]
fn pair_queue_can_cancel_or_recover_while_all_workers_are_parked() {
    for cancel in [false, true] {
        let (pairs, wanted) = paired_jobs(32, 128);
        let started = AtomicUsize::new(0);
        let release = AtomicBool::new(false);
        let start = Instant::now();
        let mut guard = Gate::new(4);
        let healthy = Headroom { commit: 12 << 30, ram: 8 << 30 };
        let mut samples = 0;
        let mut budget = || {
            if samples == 1 && started.load(Acquire) < 4 {
                return Ok(4);
            }
            samples += 1;
            let free = match samples {
                1 => healthy,
                2 | 3 => Headroom { ram: 0, ..healthy },
                _ => healthy,
            };
            if samples == 3 {
                release.store(true, Release);
            }
            guard.sample(start + RECOVERY * samples, Some(free))
        };
        let mut progress = 0;
        let mut look = |n| {
            progress = n;
            start.elapsed() < Duration::from_secs(10) && !(cancel && n > 0)
        };
        let run = |_| {
            started.fetch_add(1, Relaxed);
            while !release.load(Acquire) {
                assert!(start.elapsed() < Duration::from_secs(5));
                std::thread::yield_now();
            }
        };
        let whole = dispatch(wanted.len(), 4, Some(&pairs), &mut look, &run, &mut budget).unwrap();
        assert_eq!(whole, !cancel);
        assert_eq!(progress, if cancel { 4 } else { wanted.len() });
        assert_eq!(started.load(Relaxed), progress);
    }
}

/// A first start: nobody has a list. What a program alone makes is compiled, under the name it has when the engine creates it, and nobody is told that
/// nothing is missing.
#[test]
fn without_a_list_the_compute_programs_are_compiled() {
    let Some(gpu) = Gpu::get() else { return };
    let source = |n: u32| format!("[numthreads({n}, 1, 1)] void main() {{}}");
    let (Some(one), Some(two)) = (program("cs_6_0", &source(1)), program("cs_6_0", &source(2))) else { return };
    let compute = || Data::of(COMPUTE).written();
    let pack = Arc::new(pack_of("alone", &[(7, 3, 0, compute(), one), (8, 3, 0, compute(), two), (7, 2, 0, Data::of(PIXEL).written(), b"draws".to_vec())]));
    let of: Vec<_> = alone(&pack).iter().map(|p| (p.compute, p.mesh, p.vertex, p.pixel, p.graphics.is_none())).collect();
    assert_eq!(of, [7, 8].map(|h| (Some(h), None, None, None, true)));
    let folder = test_folder("alone");
    let kept = Compiled::open(&folder, compiled::card(&gpu.device).unwrap()).unwrap();
    let pipelines = Pipelines::with(&gpu.device, pack.clone(), 0, Some(kept)).unwrap();
    let run = |lists: &[PathBuf]| {
        let last = std::cell::Cell::new(Far::default());
        let (_, whole) = all(&pipelines, &pack, lists, Vec::new(), 2, When::Before, None, &HashMap::new(), &|far| (last.set(far), true).1).unwrap();
        (last.get().missing, last.get().made, whole)
    };
    let no_list = [folder.join("not there")];
    assert_eq!(run(&no_list), (2, 2, false));
    assert_eq!(run(&no_list), (0, 0, false), "the next start has nothing left to do and still no list");
    // The engine's own words for one of them: that is the same pipeline, and with a list everything can be there.
    let mut words = vec![1, 5];
    words.extend(7u64.to_le_bytes());
    words.push(0);
    let list = folder.join("some.pipelines");
    std::fs::write(&list, [&created::TAG[..], &(words.len() as u32).to_le_bytes(), &words].concat()).unwrap();
    assert_eq!(run(&[list]), (0, 0, true));
    drop(pipelines);
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn who_goes_on_with_what_is_left() {
    assert_eq!([(None, 24), (Some(0), 24), (Some(6), 24), (Some(99), 8)].map(|(asked, all)| rest_on(asked, all)), [None, None, Some(6), Some(8)]);
    assert!(!has_rest(Came::Whole));
    let far = |first| Far { missing: 9, made: 4, first, ..Far::default() };
    let of = |came: Result<bool, ()>, wish, first| Came::of(&came.map(|whole| (whole, None)).map_err(|()| "it failed".to_owned()), wish, &far(first));
    assert_eq!([of(Ok(true), Wish::Wait, 0), of(Ok(false), Wish::GoOn, 0)], [Came::Whole, Came::Left]);
    // It stood still, for all or for the compute programs alone, or it failed: nobody tries that in the game.
    assert_eq!([of(Ok(false), Wish::Wait, 0), of(Ok(false), Wish::GoOn, 2), of(Err(()), Wish::GoOn, 0)], [Came::Unknown; 3]);
}

/// Somebody does not wait for all of it. What is left stays undone then until somebody goes on with it: beside the game, and it is all there at the next
/// start.
#[test]
fn what_is_left_goes_on_beside_the_game() {
    let Some(gpu) = Gpu::get() else { return };
    // (Others at each run: those the driver has had before are all made before anybody looks.)
    let new = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_micros() as u32;
    let source = |n: u32| format!("groupshared uint g; [numthreads({n}, 2, 1)] void main(uint i : SV_GroupIndex) {{ uint was; InterlockedAdd(g, i ^ {new}u, was); }}");
    let Some(codes) = (1..=24).map(|n| program("cs_6_0", &source(n))).collect::<Option<Vec<_>>>() else { return };
    let programs: Vec<_> = codes.into_iter().zip(1u64..).map(|(code, hash)| (hash, 3, 0, Data::of(COMPUTE).written(), code)).collect();
    let pack = Arc::new(pack_of("the rest", &programs));
    let folder = test_folder("the-rest");
    std::fs::create_dir_all(&folder).unwrap();
    let words = |hash: u64| [&[1, 5][..], &hash.to_le_bytes(), &[0]].concat();
    let list = folder.join("some.pipelines");
    let records = (1..=24).flat_map(|hash| [&(words(hash).len() as u32).to_le_bytes()[..], &words(hash)].concat());
    std::fs::write(&list, created::TAG.iter().copied().chain(records).collect::<Vec<u8>>()).unwrap();
    let kept = folder.join("kept");
    let open = || Pipelines::with(&gpu.device, pack.clone(), 2, Some(Compiled::open(&kept, compiled::card(&gpu.device).unwrap()).unwrap())).unwrap();
    let last = std::cell::Cell::new(Far::default());
    let run = |pipelines: &Pipelines, when, most: u32| {
        let look = |far: Far| (last.set(far), far.made < most).1;
        let (_, whole) = all(pipelines, &pack, std::slice::from_ref(&list), Vec::new(), 1, when, None, &HashMap::new(), &look).unwrap();
        (whole, last.get().missing, last.get().made)
    };
    // The player goes on after the first of them.
    let before = open();
    let (whole, missing, made) = run(&before, When::Before, 1);
    assert!(!whole && missing == 24 && (1..24).contains(&made), "{made} of {missing}");
    drop(before);
    // The game: by itself it does nothing about the rest, however long it runs.
    let game = open();
    let left = || (1..=24).filter(|&hash| game.missing(&Pipeline::compute(hash, 0), false).unwrap().0 != Missing::Nothing).count() as u32;
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(left(), 24 - made);
    assert_eq!(run(&game, When::Beside, u32::MAX), (true, 24 - made, 24 - made));
    assert_eq!((left(), game.stats().made), (0, 0), "all are kept, and none stays in memory");
    drop(game);
    assert_eq!(run(&open(), When::Before, u32::MAX), (true, 0, 0), "the next start has nothing to do");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Nothing was prepared before play: the game has its compute programs compiled side by side while it starts, and only the first time.
#[test]
fn the_compute_programs_are_compiled_side_by_side_while_the_game_starts() {
    let Some(gpu) = Gpu::get() else { return };
    let source = |n: u32| format!("[numthreads({n}, 1, 1)] void main() {{}}");
    let Some(codes) = (1..=12).map(|n| program("cs_6_0", &source(n))).collect::<Option<Vec<_>>>() else { return };
    let programs: Vec<_> = codes.into_iter().zip(1u64..).map(|(code, hash)| (hash, 3, 0, Data::of(COMPUTE).written(), code)).collect();
    let pack = Arc::new(pack_of("side by side", &programs));
    let folder = test_folder("side-by-side");
    let run = || {
        let kept = Compiled::open(&folder, compiled::card(&gpu.device).unwrap()).unwrap();
        let pipelines = Pipelines::with(&gpu.device, pack.clone(), 4, Some(kept)).unwrap();
        let programs = crate::render::programs::Programs::new(pipelines, Box::new(|_| None), Duration::ZERO);
        (programs.at_once(&alone(&pack)), programs.made())
    };
    assert_eq!(run(), (12, 12));
    assert_eq!(run(), (0, 0), "they are kept: a draw has them from disk");
    let _ = std::fs::remove_dir_all(&folder);
}

/// Some pipelines of the engine's own list, as a list of its own.
fn some_of(list: &Path, every: usize, most: usize, to: &Path) -> usize {
    let have = std::fs::read(list).unwrap();
    let mut rest = &have[8..];
    let (mut out, mut n, mut taken) = (have[..8].to_vec(), 0, 0);
    while let Some((len, _)) = rest.split_first_chunk::<4>() {
        let (record, more) = rest.split_at(4 + u32::from_le_bytes(*len) as usize);
        if n % every == 0 && taken < most {
            out.extend(record);
            taken += 1;
        }
        (rest, n) = (more, n + 1);
    }
    std::fs::write(to, out).unwrap();
    taken
}

/// Both sides, with the game's own programs and the card: the other process compiles what is missing, says how far it is, ends when nobody wants to wait
/// any more, and the next one goes on there. What Windows has of it is known for as long as it is there.
#[test]
fn another_process_compiles_what_is_missing() {
    let Some(gpu) = Gpu::get() else { return };
    let pack = real();
    let engine = pack.with_extension("pipelines");
    let work_in = |folder: &Path| (folder.join("kept"), folder.join("some.pipelines"));
    let open = |folder: &Path| Compiled::open(folder, compiled::card(&gpu.device).unwrap());
    if let Some(folder) = std::env::var_os(OTHER).map(PathBuf::from) {
        let (kept, list) = work_in(&folder);
        let pack = Arc::new(Pack::open(&pack).unwrap());
        let pipelines = Pipelines::with(&gpu.device, pack.clone(), 0, Some(open(&kept).unwrap())).unwrap();
        let pipelines = pipelines.finishing(finished(&gpu.device, Some(&kept), false));
        let ended = work(pipelines, &pack, &[list], Vec::new(), 4, ByGame::handed());
        gone(if ended.is_ok() { 0 } else { 5 });
    }
    if !pack.is_file() || !engine.is_file() {
        eprintln!("the game's programs are not here: {}", pack.display());
        return;
    }
    let folder = test_folder("another");
    let (kept, list) = work_in(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    // (With the forms for fading that others drew with: [`OFTEN`].)
    let written = |n| {
        let taken = some_of(&engine, 1500, n, &list);
        let listed = created::pipelines(&list).unwrap();
        let others = often(OFTEN, &listed, &[]);
        let wanted = in_order(listed, others).len();
        assert!(wanted >= taken && taken == n);
        wanted as u32
    };
    let half = written(24);
    let other = || {
        let mut other = Command::new(std::env::current_exe().unwrap());
        other.args(["--exact", "render::prepare::tests::another_process_compiles_what_is_missing", "--test-threads=1"]).env(OTHER, &folder);
        other.stdout(std::process::Stdio::null());
        other
    };
    // Nobody wants to wait at all.
    assert_eq!(by_another(other(), &mut |_| false).unwrap().0, false);
    let first = open(&kept).unwrap().len() as u32;
    assert!(first <= half);
    // The next one has the rest to do, one with a longer list what is new in it; and then there is nothing left.
    let mut last = Far::default();
    let mut whole = || {
        let look = &mut |far| {
            last = far;
            true
        };
        let (came, place) = by_another(other(), look).unwrap();
        assert!(came);
        assert_eq!(last.done, last.work);
        assert!(last.work >= last.missing * AGAIN.div_ceil(REST));
        (last, place)
    };
    let made = |far: Far| (far.made, far.missing);
    assert_eq!(made(whole().0), (half - first, half - first));
    assert_eq!(open(&kept).unwrap().len() as u32, half);
    let n = written(48);
    assert_eq!(made(whole().0), (n - half, n - half));
    assert_eq!(open(&kept).unwrap().len() as u32, n);
    let (far, place) = whole();
    // (Also then it says that it is at work.)
    assert_eq!((made(far), far.looked), ((0, 0), n));
    // Somebody emptied Windows' folder, as far as this knows: the other half is made of all of them, and no first one.
    if let Some(place) = place {
        assert!(place.is_there() && place.bytes > 0);
        let list = || std::fs::read_dir(&kept).unwrap().flatten().map(|f| f.file_name().to_string_lossy().into_owned()).filter(|f| f.starts_with("finished-"));
        assert_eq!(list().collect::<Vec<_>>(), [format!("finished-{}.bin", place.name)]);
        std::fs::remove_file(kept.join(list().next().unwrap())).unwrap();
        assert_eq!(made(whole().0), (n, n));
        assert_eq!(open(&kept).unwrap().len() as u32, n);
        assert_eq!(made(whole().0), (0, 0));
    }
    // One that cannot do it says so: here somebody else writes the files.
    let held = open(&kept).unwrap();
    let why = by_another(other(), &mut |_| true).unwrap_err();
    assert!(why.contains("ended with"), "{why}");
    drop(held);
    // And one that is not there.
    assert!(by_another(Command::new(folder.join("nobody.exe")), &mut |_| true).is_err());
    let _ = std::fs::remove_dir_all(&folder);
}

/// A driver whose compiler crashes on one pipeline, takes memory without end over another, and crashes once on a third: all others are made, the two are
/// on the list, and the next start does not come near them. Where it crashes on ours for the sun's shadow, the title's own is made in the same go. (Programs of our own: the game's are not needed.)
#[test]
fn a_pipeline_the_driver_crashes_on_does_not_stop_the_others() {
    use crate::render::broken::tests::{CRASHES, ONCE, TAKEN, crash_on_purpose};
    const OF: &str = "TEQUILA_TEST_CRASHING";
    const ALL: u64 = 12;
    const SHADOW: u64 = 0xbe6c_e5d8_49d5_1127;
    let Some(gpu) = Gpu::get() else { return };
    let open = |folder: &Path| Compiled::open(folder, compiled::card(&gpu.device).unwrap()).unwrap();
    let files = |folder: &Path| (folder.join("kept"), folder.join("some.pack"), folder.join("some.pipelines"), folder.join("starts"));
    if let Some(folder) = std::env::var_os(OF).map(PathBuf::from) {
        let (kept, pack, list, starts) = files(&folder);
        let before = std::fs::read(&starts).unwrap_or_default();
        std::fs::write(&starts, [&before[..], b"x"].concat()).unwrap();
        larp_core::logging::init();
        crash_on_purpose(&"the start");
        let before = Memory::now().unwrap().own;
        filling::watch(move |now| now.own > before + 6 * TAKEN as u64);
        let pack = Arc::new(Pack::open(&pack).unwrap());
        let pipelines = Pipelines::with(&gpu.device, pack.clone(), 0, Some(open(&kept))).unwrap();
        let pipelines = pipelines.finishing(finished(&gpu.device, Some(&kept), false)).without(known_broken(&gpu.device, Some(&kept)));
        let ended = work(pipelines, &pack, &[list], Vec::new(), 4, ByGame::handed());
        gone(if ended.is_ok() { 0 } else { 5 });
    }
    let folder = test_folder("crashing");
    std::fs::create_dir_all(folder.join("kept")).unwrap();
    let (kept, pack, list, starts) = files(&folder);
    let mut programs = Vec::new();
    for hash in 1..=ALL {
        let Some(code) = program("cs_6_0", &format!("[numthreads({hash}, 1, 1)] void main() {{}}")) else { return };
        programs.push((hash, 3, 0, Data::of(COMPUTE).written(), code));
    }
    for (form, wide) in [(0, 1), (crate::render::pack::TITLES, 2)] {
        let Some(code) = program("cs_6_0", &format!("[numthreads(1, {wide}, 1)] void main() {{}}")) else { return };
        programs.push((SHADOW, 3, form, Data::of(COMPUTE).written(), code));
    }
    std::fs::write(&pack, crate::render::pack::tests::written(&programs)).unwrap();
    let words = |hash: u64| [&[1, 5][..], &hash.to_le_bytes(), &[0]].concat();
    let records = (1..=ALL).chain([SHADOW]).flat_map(|hash| [&(words(hash).len() as u32).to_le_bytes()[..], &words(hash)].concat());
    std::fs::write(&list, created::TAG.iter().copied().chain(records).collect::<Vec<u8>>()).unwrap();
    // (From a place of its own, always the same: Windows' file of finished code belongs to the path, and the tests beside this one use it, too.)
    let program = folder.with_file_name("crashing.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &program).unwrap();
    let start = |crashes: &str| {
        let mut other = Command::new(&program);
        other.args(["--exact", "render::prepare::tests::a_pipeline_the_driver_crashes_on_does_not_stop_the_others", "--test-threads=1"]);
        other.env(OF, &folder).env(CRASHES, crashes).env(ONCE, folder.join("crashed")).stdout(std::process::Stdio::null());
        let _ = std::fs::remove_file(&starts);
        let mut all = Vec::new();
        let came = by_another(other, &mut |far| (all.push(far), true).1).map(|(whole, _)| whole);
        (came, *all.last().unwrap(), std::fs::read(&starts).unwrap().len(), all.is_sorted_by_key(|far| far.done))
    };
    let named = || {
        let text = std::fs::read_to_string(kept.join(broken::FILE)).unwrap_or_default();
        let mut all: Vec<String> = text.lines().skip(1).map(|line| line.split_once(' ').unwrap().1.to_owned()).collect();
        all.sort();
        all
    };
    const CRASHING: &str = "0000000000000003,0000000000000008!,0000000000000005?,be6ce5d849d51127~";
    let (came, far, count, forward) = start(CRASHING);
    println!("{came:?}, {far:?}, {count} starts");
    assert_eq!(came, Ok(true));
    assert!(forward && far.made == far.missing && far.done == far.work, "{far:?}");
    assert_eq!(named(), ["compute 0000000000000003", "compute 0000000000000008", "compute be6ce5d849d51127"]);
    // (With the title's own for the shadow.)
    assert_eq!(open(&kept).len() as u64, ALL - 2 + 1);
    // Each of the three crashed twice, among others or alone; the other once at the most by itself.
    assert!((4..=8).contains(&count), "{count} starts");
    // The next start leaves them alone and has nothing left to do.
    let (came, far, count, _) = start(CRASHING);
    assert_eq!((came, far.looked as u64, far.missing, count), (Ok(true), ALL + 1, 0, 1));
    // In play their draws have nothing to wait for, and the reason has the name; the others come from disk.
    {
        let pack = Arc::new(Pack::open(&pack).unwrap());
        let pipelines = Pipelines::with(&gpu.device, pack, 2, Some(open(&kept))).unwrap().without(known_broken(&gpu.device, Some(&kept)));
        let of = |hash| Pipeline { compute: Some(hash), mesh: None, vertex: None, pixel: None, graphics: None, form: 0 };
        let made = [3, 4, 5, SHADOW].map(|hash| pipelines.get(&of(hash), false));
        let there = made.each_ref().map(|made| made.wait(Duration::from_secs(20)).is_some());
        assert_eq!((there, pipelines.stats().from_disk), ([false, true, true, true], 3));
        let why = made[0].failed().unwrap();
        println!("{why}");
        assert!(why.starts_with("compute 0000000000000003: this driver's compiler crashes on it"), "{why}");
        assert_eq!(pipelines.keep(&of(3), false), Ok(false));
    }
    // Where it crashes whatever it does, it ends after a few tries, and no pipeline is blamed.
    let (came, _, count, _) = start("the start");
    assert!(came.is_err_and(|why| why.contains("ended with")) && count == Runs::IDLE as usize, "{count} starts");
    assert_eq!(named().len(), 3);
    let _ = std::fs::remove_file(&program);
    let _ = std::fs::remove_dir_all(&folder);
}

/// What it costs to have the engine's pipelines compiled: one line for each of some of them, in the file `TEQUILA_TEST_COSTS`. For the order they are
/// compiled in, and for saying how long it takes. It tells nothing in a program the driver already keeps something for: start it under a new name.
/// `TEQUILA_TEST_HOW`: `random` (so many as `TEQUILA_TEST_COUNT`), or `same` (some of each pixel program's, one after another).
#[test]
#[ignore = "a measurement"]
fn what_a_pipeline_costs() {
    let Some(gpu) = Gpu::get() else { return };
    let variable = |name: &str| std::env::var(name).ok();
    let pack = Arc::new(Pack::open(&real()).unwrap());
    let all = created::pipelines(&real().with_extension("pipelines")).unwrap();
    let count = |of: &dyn Fn(&Pipeline) -> Option<(u64, u64)>| all.iter().filter_map(of).collect::<std::collections::HashSet<_>>().len();
    println!(
        "{} pipelines: {} of compute ({} programs), {} without a pixel program ({} programs before it), {} pixel programs, {} pairs with one",
        all.len(),
        all.iter().filter(|p| p.compute.is_some()).count(),
        count(&|p| p.compute.map(|c| (c, 0))),
        all.iter().filter(|p| p.compute.is_none() && p.pixel.is_none()).count(),
        count(&|p| if p.compute.is_none() && p.pixel.is_none() { p.mesh.or(p.vertex).map(|v| (v, 0)) } else { None }),
        count(&|p| p.pixel.map(|p| (p, 0))),
        count(&|p| p.pixel.map(|x| (x, p.mesh.or(p.vertex).unwrap_or(0)))),
    );
    // (A plain row of numbers that looks like chance, the same every time.)
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut chance = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let most: usize = variable("TEQUILA_TEST_COUNT").and_then(|n| n.parse().ok()).unwrap_or(1500);
    // Groups: the pipelines of one are compiled one after another.
    let groups: Vec<Vec<usize>> = if variable("TEQUILA_TEST_HOW").as_deref() == Some("same") {
        let mut of = std::collections::BTreeMap::<u64, Vec<usize>>::new();
        all.iter().enumerate().filter_map(|(i, p)| Some((p.pixel?, i))).for_each(|(p, i)| of.entry(p).or_default().push(i));
        let mut many: Vec<_> = of.into_values().filter(|g| g.len() >= 6).collect();
        (0..most.min(many.len())).map(|_| many.swap_remove(chance(many.len()))).map(|g| g.into_iter().take(6).collect()).collect()
    } else {
        (0..most).map(|_| vec![chance(all.len())]).collect()
    };
    let folder = test_folder("costs");
    let kept = Compiled::open(&folder, compiled::card(&gpu.device).unwrap()).unwrap();
    let pipelines = Pipelines::with(&gpu.device, pack.clone(), 0, Some(kept)).unwrap();
    let lines = Mutex::new(vec!["group,place,index,kind,first,pixel,first_bytes,pixel_bytes,ms".to_owned()]);
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() - 2);
    let began = Instant::now();
    each(groups.len(), threads, &mut |_| true, &|g| {
        for (place, &i) in groups[g].iter().enumerate() {
            let p = &all[i];
            let (first, stage) = if let Some(c) = p.compute { (c, Stage::Compute) } else if let Some(m) = p.mesh { (m, Stage::Mesh) } else { (p.vertex.unwrap_or(0), Stage::Vertex) };
            let bytes = |hash: u64, stage| pack.find(hash, stage).map_or(0, |f| f.code.len());
            let pixel = p.pixel.map_or(0, |h| bytes(h, Stage::Pixel));
            let began = Instant::now();
            let made = pipelines.keep(p, false);
            let ms = began.elapsed().as_secs_f64() * 1000.0;
            if made == Ok(true) {
                let line = format!("{g},{place},{i},{},{first:x},{:x},{},{pixel},{ms:.2}", name(stage), p.pixel.unwrap_or(0), bytes(first, stage));
                lock(&lines).push(line);
            }
        }
    });
    let lines = lock(&lines).join("\n");
    println!("{} compiled in {:.1} s with {threads} threads", lines.lines().count() - 1, began.elapsed().as_secs_f64());
    if let Some(file) = variable("TEQUILA_TEST_COSTS") {
        std::fs::write(file, lines).unwrap();
    }
    println!("kept beside it: {:?}", driver::files());
    drop(pipelines);
    let _ = std::fs::remove_dir_all(&folder);
}

/// What is to be compiled anew goes, and what says what there is to compile stays.
#[test]
fn a_new_beginning_takes_away_only_what_can_be_compiled_again() {
    let at = std::env::temp_dir().join(format!("larp-again-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&at);
    std::fs::create_dir_all(&at).unwrap();
    let there = || {
        let mut all: Vec<_> = std::fs::read_dir(&at).unwrap().flatten().map(|f| f.file_name().into_string().unwrap()).collect();
        all.sort();
        all
    };
    for name in ["pipelines.bin", "pipelines.list", "broken.txt", "ready-1.bin", "finished-2.bin", "created.bin", "drawn.bin", "places.bin", "ready-notes.txt"] {
        std::fs::write(at.join(name), "x").unwrap();
    }
    assert_eq!(gone_from(&at, false).unwrap(), 1);
    assert_eq!(there().len(), 8);
    assert_eq!(gone_from(&at, true).unwrap(), 4);
    assert_eq!(there(), ["created.bin", "drawn.bin", "places.bin", "ready-notes.txt"]);
    std::fs::remove_dir_all(&at).unwrap();
}

/// Everything is made, and the process that made it hangs at its end: the game begins all the same, and that everything is there is known. (It needs no
/// card.)
#[test]
fn the_game_does_not_wait_for_a_process_that_is_through_and_stays() {
    const HANGS: &str = "TEQUILA_TEST_HANGS";
    if std::env::var_os(HANGS).is_some() {
        let game = ByGame::handed().unwrap();
        game.goes_on(Far { looked: 10, ..Far::default() });
        game.sheet.whole.store(1, Release);
        std::thread::sleep(Duration::from_secs(120));
        gone(0);
    }
    let mut other = Command::new(std::env::current_exe().unwrap());
    other.args(["--exact", "render::prepare::tests::the_game_does_not_wait_for_a_process_that_is_through_and_stays", "--test-threads=1"]);
    other.env(HANGS, "1").stdout(std::process::Stdio::null());
    let (began, mut last) = (Instant::now(), Far::default());
    let came = by_another(other, &mut |far| (last = far, true).1).map(|(whole, _)| whole);
    assert_eq!((came, last.looked), (Ok(true), 10));
    let took = began.elapsed();
    assert!(took >= LEAVES && took < LEAVES + Duration::from_secs(20), "{took:?}");
}

#[test]
fn a_driver_that_does_not_come_back_is_noticed() {
    use std::os::windows::process::ExitStatusExt;
    let began = Instant::now();
    let mut still = Still::new(began);
    let mut at = |s: u64, made| still.look(made, began + Duration::from_secs(s)).as_secs();
    assert_eq!([at(1, 0), at(2, 0), at(3, 1), at(4, 1), at(5, 1)], [1, 2, 0, 1, 2]);
    // The PC slept for an hour: that says nothing of the driver.
    assert_eq!((at(3605, 1), at(3606, 2)), (3, 0));
    // Whoever started that process goes on as after a crash.
    assert!(crashed(ExitStatus::from_raw(STOOD_STILL)));
}

#[test]
fn a_driver_that_refuses_everything_is_noticed() {
    use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY};
    let why = |of: windows::core::HRESULT| format!("mesh 1 with pixel 2: the card refuses it: {}", windows::core::Error::from_hresult(of));
    assert!(for_memory(&why(E_OUTOFMEMORY)) && !for_memory(&why(E_INVALIDARG)));
    assert!(refuses(REFUSED, false, || true));
    // A few of them, one that was made, or a PC that has none left.
    assert!(!refuses(REFUSED - 1, false, || true) && !refuses(5000, true, || true) && !refuses(5000, false, || false));
}

/// The process that compiles ends because the driver refuses everything: nobody starts another, and the reason is said. (It needs no card.)
#[test]
fn nobody_goes_on_where_the_driver_refuses_everything() {
    const REFUSED_AT: &str = "TEQUILA_TEST_REFUSES";
    if let Some(starts) = std::env::var_os(REFUSED_AT) {
        let before = std::fs::read(&starts).unwrap_or_default();
        std::fs::write(&starts, [&before[..], b"x"].concat()).unwrap();
        ByGame::handed().unwrap().goes_on(Far { looked: 200, missing: 150, made: 130, ..Far::default() });
        gone(REFUSES);
    }
    let folder = test_folder("refuses");
    std::fs::create_dir_all(&folder).unwrap();
    let starts = folder.join("starts");
    let mut other = Command::new(std::env::current_exe().unwrap());
    other.args(["--exact", "render::prepare::tests::nobody_goes_on_where_the_driver_refuses_everything", "--test-threads=1"]);
    other.env(REFUSED_AT, &starts).stdout(std::process::Stdio::null());
    let why = by_another(other, &mut |_| true).map(|(whole, _)| whole).unwrap_err();
    assert!(why.contains("clean installation"), "{why}");
    assert_eq!(std::fs::read(&starts).unwrap(), b"x");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn the_other_process_has_a_log_of_its_own() {
    assert_eq!(own_log(Path::new(r"C:\logs\tequila-native.log")), Some(PathBuf::from(r"C:\logs\tequila-native-prepare.log")));
    assert_eq!(own_log(Path::new("")), None);
}
